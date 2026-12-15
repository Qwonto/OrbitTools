//! Offline SubRip retiming. All arithmetic is integer milliseconds or exact ratios.
#![forbid(unsafe_code)]
use std::{
    env,
    ffi::{OsStr, OsString},
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

const HELP: &str = r#"subtitle-shift | Sync an SRT without editing the original

  subtitle-shift INPUT.srt --shift SIGNED_MS [--clip] [--output NEW.srt]
  subtitle-shift INPUT.srt --sync OLD_MS:NEW_MS OLD_MS:NEW_MS [--clip] [--output NEW.srt]

  --shift 750        Delay subtitles by 750 milliseconds.
  --shift -250       Show subtitles 250 milliseconds earlier.
  --sync 1000:1100 61000:61400
                     Match two events and correct constant drift (milliseconds).
  --clip             Explicitly discard cues before zero and trim crossing starts.
  --output NEW.srt   Create a new file, never replace an existing one.
  -h, --help         Show this guide. Use --version to print the version.

Without --output this is a preview: no files are created.
UTF-8 SRT with comma milliseconds; maximum 16 MiB. All times are in milliseconds.
"#;
const MAX_INPUT: u64 = 16 * 1024 * 1024;
const MAX_MS: i64 = 360_000_000 - 1;
const MAX_LINES: usize = 500_000;
const MAX_CUES: usize = 100_000;
type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Copy, Clone)]
struct Mapping {
    old: i64,
    new: i64,
    numerator: i64,
    denominator: i64,
}
impl Mapping {
    fn shift(offset: i64) -> Self {
        Self {
            old: 0,
            new: offset,
            numerator: 1,
            denominator: 1,
        }
    }
    fn sync(a: (i64, i64), b: (i64, i64)) -> Result<Self> {
        let numerator = b.1 - a.1;
        let denominator = b.0 - a.0;
        if numerator <= 0 || denominator <= 0 {
            return Err("Both old and new anchor times must increase.".into());
        }
        if numerator * 2 < denominator || denominator * 2 < numerator {
            return Err("Sync rate must be between 0.5x and 2x. Check your anchors.".into());
        }
        Ok(Self {
            old: a.0,
            new: a.1,
            numerator,
            denominator,
        })
    }
    // Numerators stay below 2 * MAX_MS^2. Rounding is deferred until after
    // negative-time and upper-bound checks, including fractional milliseconds.
    fn exact(self, t: i64) -> i64 {
        (t - self.old) * self.numerator + self.new * self.denominator
    }
    fn round_nonnegative(self, scaled: i64) -> i64 {
        (scaled + self.denominator / 2) / self.denominator
    }
}

fn ms(value: &str, signed: bool) -> Result<i64> {
    let n: i64 = value
        .parse()
        .map_err(|_| "Expected integer milliseconds.")?;
    if !((if signed { -MAX_MS } else { 0 })..=MAX_MS).contains(&n) {
        return Err("Milliseconds out of range (absolute limit 359999999).".into());
    }
    Ok(n)
}
fn anchor(value: &OsStr) -> Result<(i64, i64)> {
    let (a, b) = value
        .to_str()
        .and_then(|s| s.split_once(':'))
        .ok_or("Expected OLD_MS:NEW_MS.")?;
    Ok((ms(a, false)?, ms(b, false)?))
}

#[derive(Debug)]
struct Options {
    input: PathBuf,
    output: Option<PathBuf>,
    map: Mapping,
    clip: bool,
}
fn options(args: Vec<OsString>) -> Result<Options> {
    let mut args = args.into_iter();
    let mut input = None;
    let mut output = None;
    let mut map = None;
    let mut clip = false;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--shift") if map.is_none() => {
                let v = args.next().ok_or("Missing --shift milliseconds.")?;
                map = Some(Mapping::shift(ms(
                    v.to_str().ok_or("Invalid offset.")?,
                    true,
                )?));
            }
            Some("--sync") if map.is_none() => {
                let a = anchor(&args.next().ok_or("Missing first --sync anchor.")?)?;
                let b = anchor(&args.next().ok_or("Missing second --sync anchor.")?)?;
                map = Some(Mapping::sync(a, b)?);
            }
            Some("--clip") if !clip => clip = true,
            Some("--output") if output.is_none() => {
                let p = args.next().ok_or("Missing new SRT path.")?;
                if p.to_string_lossy().starts_with('-') {
                    return Err("Use a path, e.g. ./-file.srt, for --output.".into());
                }
                output = Some(PathBuf::from(p));
            }
            Some(s) if s.starts_with('-') => {
                return Err("Unknown or repeated option. Use --help.".into())
            }
            _ if input.is_none() => input = Some(PathBuf::from(arg)),
            _ => return Err("Expected one input file. Use --help.".into()),
        }
    }
    Ok(Options {
        input: input.ok_or("Provide INPUT.srt. Use --help for examples.")?,
        output,
        map: map.ok_or("Choose one of --shift or --sync.")?,
        clip,
    })
}

fn timestamp(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() != 12 || b[2] != b':' || b[5] != b':' || b[8] != b',' {
        return None;
    }
    let digits = |part: &[u8]| {
        part.iter().try_fold(0i64, |n, d| {
            d.is_ascii_digit().then(|| n * 10 + i64::from(d - b'0'))
        })
    };
    let h = digits(&b[..2])?;
    let m = digits(&b[3..5])?;
    let sec = digits(&b[6..8])?;
    let millis = digits(&b[9..])?;
    (m < 60 && sec < 60).then_some(((h * 60 + m) * 60 + sec) * 1000 + millis)
}
fn clock(t: i64) -> String {
    format!(
        "{:02}:{:02}:{:02},{:03}",
        t / 3_600_000,
        t / 60_000 % 60,
        t / 1000 % 60,
        t % 1000
    )
}
fn trim_start(s: &str) -> &str {
    s.trim_start_matches([' ', '\t'])
}
fn trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\r', '\n'])
}

struct Timing<'a> {
    start: i64,
    end: i64,
    prefix: &'a str,
    separator: &'a str,
    suffix: &'a str,
}
fn timing(line: &str) -> Option<Timing<'_>> {
    let a = trim_start(line);
    let start = timestamp(a.get(..12)?)?;
    let after_start = a.get(12..)?;
    let b = trim_start(trim_start(after_start).strip_prefix("-->")?);
    let end = timestamp(b.get(..12)?)?;
    let suffix = b.get(12..)?;
    if !suffix.is_empty() && !suffix.starts_with([' ', '\t', '\r', '\n']) {
        return None;
    }
    // Positioned SubRip cues use X1:... X2:... Y1:... Y2:... after the end.
    let mut tags = trim(suffix).split_ascii_whitespace().peekable();
    if tags.peek().is_some() {
        for name in ["X1:", "X2:", "Y1:", "Y2:"] {
            let n = tags.next()?.strip_prefix(name)?;
            if n.is_empty() || !n.bytes().all(|d| d.is_ascii_digit()) {
                return None;
            }
        }
        if tags.next().is_some() {
            return None;
        }
    }
    Some(Timing {
        start,
        end,
        prefix: &line[..line.len() - a.len()],
        separator: &after_start[..after_start.len() - b.len()],
        suffix,
    })
}

#[derive(Debug, Default)]
struct Summary {
    kept: usize,
    trimmed: usize,
    dropped: usize,
    min_start: i64,
    max_end: i64,
    overlaps: usize,
}
#[derive(Debug)]
struct Retimed {
    srt: String,
    stats: Summary,
}
fn retime(input: &str, map: Mapping, clip: bool) -> Result<Retimed> {
    if input.contains('\0') {
        return Err("Embedded NUL or UTF-16 input. Convert to UTF-8 first.".into());
    }
    if input.as_bytes().iter().filter(|b| **b == b'\n').count() >= MAX_LINES {
        return Err("Too many lines (limit: 500000).".into());
    }
    if input
        .split_inclusive('\n')
        .any(|line| line.trim_end_matches("\r\n").contains('\r'))
    {
        return Err("Use CRLF or LF line endings.".into());
    }
    let mut out = String::with_capacity(input.len());
    let mut stats = Summary {
        min_start: MAX_MS,
        ..Summary::default()
    };
    let raw = input.strip_prefix('\u{feff}').unwrap_or(input);
    if raw.len() != input.len() {
        out.push('\u{feff}');
    }
    let mut iter = raw.split_inclusive('\n').enumerate().peekable();
    let mut previous_start = None;
    let mut cues = 0usize;
    while let Some((line_no, first)) = iter.next() {
        if trim(first).is_empty() {
            out.push_str(first);
            continue;
        }
        cues += 1;
        if cues > MAX_CUES {
            return Err("Too many cues (limit: 100000).".into());
        }
        let block_start = out.len();
        let (i, ts) = if trim(first).bytes().all(|b| b.is_ascii_digit()) {
            out.push_str(first);
            iter.next()
                .ok_or_else(|| format!("Line {}: missing timing after cue number.", line_no + 1))?
        } else {
            (line_no, first)
        };
        let issue = |why: &str| format!("Line {}: {why}", i + 1);
        let t = timing(ts).ok_or_else(|| issue("expected HH:MM:SS,mmm --> HH:MM:SS,mmm."))?;
        if t.start >= t.end {
            return Err(issue("cue duration must be positive."));
        }
        if previous_start.is_some_and(|p| t.start < p) {
            return Err(issue("cue starts are not chronological."));
        }
        previous_start = Some(t.start);
        let start = map.exact(t.start);
        let end = map.exact(t.end);
        if start < 0 && !clip {
            return Err(issue(
                "cue would start before zero. Review your shift or use --clip.",
            ));
        }
        if end > MAX_MS * map.denominator {
            return Err(issue("cue would exceed 99:59:59,999."));
        }
        let drop = end <= 0;
        if !drop {
            let a = map.round_nonnegative(start.max(0));
            let b = map.round_nonnegative(end);
            if a >= b {
                return Err(issue("duration would round to zero milliseconds."));
            }
            stats.trimmed += usize::from(start < 0);
            stats.kept += 1;
            stats.min_start = stats.min_start.min(a);
            stats.overlaps += usize::from(a < stats.max_end);
            stats.max_end = stats.max_end.max(b);
            out.push_str(t.prefix);
            out.push_str(&clock(a));
            out.push_str(t.separator);
            out.push_str(&clock(b));
            out.push_str(t.suffix);
        }
        let mut has_text = false;
        while let Some(&(row, line)) = iter.peek() {
            if trim(line).is_empty() {
                break;
            }
            if timing(line).is_some() {
                return Err(format!(
                    "Line {}: possible cue without a blank separator.",
                    row + 1
                ));
            }
            has_text = true;
            if !drop {
                out.push_str(line);
            }
            iter.next();
        }
        if !has_text {
            return Err(issue("missing subtitle text."));
        }
        if drop {
            out.truncate(block_start);
            stats.dropped += 1;
            // Do not retain whitespace for a discarded block.
            while iter.peek().is_some_and(|(_, line)| trim(line).is_empty()) {
                iter.next();
            }
        }
    }
    if stats.kept == 0 {
        return Err("No subtitle cues remain; nothing to write.".into());
    }
    Ok(Retimed { srt: out, stats })
}

fn read_input(path: &Path) -> Result<String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("Cannot inspect input: {e}"))?;
    if !meta.file_type().is_file() {
        return Err("Select a regular file, not a link or directory.".into());
    }
    if meta.len() > MAX_INPUT {
        return Err("Input exceeds 16 MiB.".into());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|f| f.take(MAX_INPUT + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("Cannot read input: {e}"))?;
    if bytes.len() as u64 > MAX_INPUT {
        return Err("Input exceeds 16 MiB.".into());
    }
    String::from_utf8(bytes).map_err(|_| "UTF-8 input required (optional BOM).".to_owned())
}
fn write_new(path: &Path, text: &str) -> Result<()> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("srt"))
    {
        return Err("Output needs a .srt extension.".into());
    }
    // Prevent writing to NTFS alternate data streams, even on non-Windows test hosts.
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::Normal(s) if s.to_string_lossy().contains(':')))
    {
        return Err("Output path cannot contain an alternate data stream.".into());
    }
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("Cannot create output (choose an unused filename): {e}"))?;
    f.write_all(text.as_bytes())
        .and_then(|_| f.sync_all())
        .map_err(|e| format!("Write failed; a partial new file may remain: {e}"))
}

fn run() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.is_empty() || args.len() == 1 && (args[0] == "--help" || args[0] == "-h") {
        return io::stdout()
            .write_all(HELP.as_bytes())
            .map_err(|e| e.to_string());
    }
    if args.len() == 1 && args[0] == "--version" {
        return writeln!(io::stdout(), "subtitle-shift {}", env!("CARGO_PKG_VERSION"))
            .map_err(|e| e.to_string());
    }
    let opts = options(args)?;
    let doc = read_input(&opts.input)?;
    let changed = retime(&doc, opts.map, opts.clip)?;
    if let Some(path) = opts.output.as_ref() {
        write_new(path, &changed.srt)?;
    }
    let s = changed.stats;
    writeln!(
        io::stdout(),
        "{}: {} cues | {} to {}\nTrimmed: {} | Dropped: {} | Overlapping starts: {}",
        if opts.output.is_some() {
            "Saved"
        } else {
            "Preview"
        },
        s.kept,
        clock(s.min_start),
        clock(s.max_end),
        s.trimmed,
        s.dropped,
        s.overlaps
    )
    .map_err(|e| e.to_string())
}
fn main() -> ExitCode {
    if let Err(e) = run() {
        let _ = writeln!(io::stderr(), "subtitle-shift: {e}");
        return ExitCode::from(2);
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    const DOC: &str = include_str!("../samples/clip.srt");
    #[test]
    fn exact_clock_roundtrip() {
        for t in (0..=MAX_MS)
            .step_by(1067)
            .chain([0, 1, 999, 59_999, 60_000, 3_600_000, MAX_MS])
        {
            assert_eq!(timestamp(&clock(t)), Some(t));
        }
    }
    #[test]
    fn unchanged_bytes_with_bom_crlf_and_position() {
        let input = "\u{feff}01\r\n 00:00:00,123 \t--> 00:00:05,123 X1:0 X2:5 Y1:2 Y2:9\r\n  Бегом!\r\n<i>к двери</i>\r\n\r\n";
        let result = retime(input, Mapping::shift(0), false).unwrap();
        assert_eq!(result.srt, input);
    }
    #[test]
    fn exact_offset_unindexed_cues_and_final_no_newline() {
        let doc = "00:00:59,999-->00:59:59,999\nText";
        assert_eq!(
            retime(doc, Mapping::shift(1), false).unwrap().srt,
            "00:01:00,000-->01:00:00,000\nText"
        );
    }
    #[test]
    fn two_point_and_fractional_rounding() {
        let m = Mapping::sync((1000, 1100), (61000, 61400)).unwrap();
        assert_eq!(m.round_nonnegative(m.exact(1000)), 1100);
        assert_eq!(m.round_nonnegative(m.exact(61000)), 61400);
        assert_eq!(m.round_nonnegative(m.exact(31000)), 31250);
        let half = Mapping::sync((0, 0), (2, 1)).unwrap();
        assert_eq!(half.round_nonnegative(half.exact(1)), 1);
        assert!(Mapping::sync((0, 0), (3, 1)).is_err());
        assert!(Mapping::sync((9, 0), (8, 1)).is_err());
    }
    #[test]
    fn refuse_fractional_negative_time_or_zero_duration() {
        let shift = Mapping::sync((1, 0), (3, 1)).unwrap();
        assert!(retime("00:00:00,000 --> 00:00:00,100\nx", shift, false).is_err());
        assert!(retime("00:00:00,002 --> 00:00:00,003\nx", shift, false).is_err());
    }
    #[test]
    fn forbid_clipping_by_default_or_clipping_everything() {
        assert!(retime(DOC, Mapping::shift(-1251), false).is_err());
        assert!(retime(DOC, Mapping::shift(-12500), true).is_err());
        let res = retime(DOC, Mapping::shift(-10500), true).unwrap();
        assert_eq!(
            (res.stats.kept, res.stats.dropped, res.stats.trimmed),
            (1, 1, 1)
        );
        assert!(res
            .srt
            .replace("\r\n", "\n")
            .starts_with("2\n00:00:00,000 --> 00:00:02,000"));
        assert!(!res.srt.contains("хлопок"));
    }
    #[test]
    fn reject_bad_format_and_reversed_or_disordered_times() {
        for bad in [
            "",
            "\u{feff}",
            "\0",
            "00:00:01,001 --> 00:00:00,000\nx",
            "00:60:00,001 --> 01:00:10,000\nx",
            "00:00:01.100 --> 00:00:03,000\nx",
            "00:00:01,000 --> 00:00:02,0000\nx",
            "00:00:01,000 --> 00:00:02,000 garbage\nx",
            "00:00:01,000 --> 00:00:02,000\n",
            "1\n00:00:02,000 --> 00:00:03,000\nx\n\n2\n00:00:01,000 --> 00:00:02,000\ny",
            "1\n00:00:02,000 --> 00:00:03,000\nx\n2\n00:00:05,000 --> 00:00:06,000\ny",
            "🤔строка,000 --> 00:22:05,000\nx",
        ] {
            assert!(retime(bad, Mapping::shift(0), false).is_err(), "{bad}");
        }
    }
    #[test]
    fn prevent_wrapping_over_100_hours() {
        assert!(retime("99:59:59,990 --> 99:59:59,999\nx", Mapping::shift(1), false).is_err());
        assert!(ms("9223372036854775807", true).is_err());
        assert!(ms("-9223372036854775808", true).is_err());
    }
    #[test]
    fn count_overlaps_including_nested_cues() {
        let input="00:00:00,001 --> 00:00:08,001\na\n\n00:00:00,002 --> 00:00:01,001\nb\n\n00:00:01,003 --> 00:00:02,001\nc";
        assert_eq!(
            retime(input, Mapping::shift(0), false)
                .unwrap()
                .stats
                .overlaps,
            2
        );
    }
}
