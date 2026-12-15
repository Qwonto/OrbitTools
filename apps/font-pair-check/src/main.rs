#![forbid(unsafe_code)]
//! Which code points in this actual copy rely on fallback, or lack a mapping?
use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use ttf_parser::{
    cmap::{Format, Subtable},
    Face,
};

const MAX_TEXT: usize = 2 * 1024 * 1024;
const MAX_FONT: usize = 32 * 1024 * 1024;
const MAX_UNIQUE: usize = 65_536;
const HELP: &str = r#"Orbit / Font Pair Check  0.1.0
Check a real text against one or two local OpenType fonts, without installing them.

font-pair-check [OPTIONS] COPY.txt PRIMARY.ttf [FALLBACK.ttf]

COPY.txt          UTF-8 text file, or - for stdin. Maximum 2 MiB.
Fonts             Local TTF, OTF or TTC; up to 32 MiB per file.
--primary-index N  Select face N from the primary collection (default 0)
--fallback-index N Select face N from the fallback collection (default 0)
--limit N          Show 1..1000 distinct findings (default 60)
--json             Emit a machine-readable report (no source text or paths)
--notices          Print the license for ttf-parser
--                 End options for paths starting with a dash

Exit 0 all checked scalar values mapped; 1 missing or review; 2 input error.
Not a renderer: check shaping, positioning, emoji and final layout separately."#;
const NOTICE: &str = concat!(
    "ttf-parser 0.25.1 / MIT\n",
    include_str!("../THIRD_PARTY_NOTICES.txt")
);
type Result<T> = std::result::Result<T, String>;
#[derive(Default)]
struct Options {
    paths: Vec<PathBuf>,
    primary_index: u32,
    fallback_index: Option<u32>,
    limit: usize,
    json: bool,
}
fn number(args: &mut impl Iterator<Item = OsString>) -> Result<u32> {
    args.next()
        .and_then(|v| v.into_string().ok()?.parse().ok())
        .ok_or_else(|| "Expected a non-negative integer".into())
}
fn options(mut args: impl Iterator<Item = OsString>) -> Result<Option<Options>> {
    let mut c = Options {
        limit: 60,
        ..Default::default()
    };
    let mut end = false;
    while let Some(a) = args.next() {
        if !end {
            match a.to_str() {
                Some("--") => {
                    end = true;
                    continue;
                }
                Some("--help" | "-h") => {
                    println!("{HELP}");
                    return Ok(None);
                }
                Some("--notices") => {
                    println!("{NOTICE}");
                    return Ok(None);
                }
                Some("--json") => {
                    c.json = true;
                    continue;
                }
                Some("--primary-index") => {
                    c.primary_index = number(&mut args)?;
                    continue;
                }
                Some("--fallback-index") => {
                    c.fallback_index = Some(number(&mut args)?);
                    continue;
                }
                Some("--limit") => {
                    c.limit = number(&mut args)? as usize;
                    if !(1..=1000).contains(&c.limit) {
                        return Err("--limit must be 1..1000".into());
                    }
                    continue;
                }
                Some(x) if x.starts_with('-') && x != "-" => {
                    return Err("Unknown option; use --help".into())
                }
                _ => {}
            }
        }
        c.paths.push(a.into());
    }
    if !(2..=3).contains(&c.paths.len()) {
        return Err("Use: font-pair-check COPY.txt PRIMARY.ttf [FALLBACK.ttf]. See --help.".into());
    }
    if c.paths.len() == 2 && c.fallback_index.is_some() {
        return Err("--fallback-index requires a fallback file".into());
    }
    Ok(Some(c))
}
fn read_limited(reader: impl Read, cap: usize) -> Result<Vec<u8>> {
    let mut b = Vec::new();
    reader
        .take(cap as u64 + 1)
        .read_to_end(&mut b)
        .map_err(|_| "Read error")?;
    if b.len() > cap {
        return Err(format!("Input exceeds {} MiB", cap / (1024 * 1024)));
    }
    Ok(b)
}
fn local(path: &Path, cap: usize) -> Result<Vec<u8>> {
    if !path.is_file() {
        return Err("Expected an existing regular file".into());
    }
    read_limited(
        File::open(path).map_err(|_| "Cannot open the selected file")?,
        cap,
    )
}
struct Font<'a> {
    maps: Vec<Subtable<'a>>,
    n_glyphs: u16,
}
impl<'a> Font<'a> {
    fn parse(data: &'a [u8], index: u32) -> Result<Self> {
        let face = Face::parse(data, index)
            .map_err(|_| "Cannot read font face; check format and index")?;
        let tabs = face
            .tables()
            .cmap
            .ok_or("Font has no character map")?
            .subtables;
        if tabs.len() > 64 {
            return Err("Unsupported character map: over 64 subtables".into());
        }
        let mut maps = Vec::new();
        for i in 0..tabs.len() {
            let map = tabs
                .get(i)
                .ok_or("Malformed or unsupported character subtable")?;
            if !map.is_unicode()
                || matches!(
                    map.format,
                    Format::MixedCoverage
                        | Format::ManyToOneRangeMappings(_)
                        | Format::UnicodeVariationSequences(_)
                )
            {
                continue;
            }
            maps.push(map);
        }
        if maps.is_empty() {
            return Err(
                "No supported Unicode character map; symbol and last-resort maps are not used"
                    .into(),
            );
        }
        Ok(Self {
            maps,
            n_glyphs: face.number_of_glyphs(),
        })
    }
    fn contains(&self, c: char) -> bool {
        self.maps.iter().any(|m| {
            m.glyph_index(c as u32)
                .is_some_and(|id| id.0 != 0 && id.0 < self.n_glyphs)
        })
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
enum Class {
    Missing,
    Review,
    Fallback,
    Primary,
}
impl Class {
    fn tag(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Review => "review",
            Self::Fallback => "fallback",
            Self::Primary => "primary",
        }
    }
}
#[derive(Debug)]
struct Hit {
    ch: char,
    occurrences: usize,
    line: usize,
    column: usize,
    class: Class,
}
#[derive(Default, Debug)]
struct Summary {
    // One entry per scalar, not per UTF-8 byte or occurrence.
    details: Vec<Hit>,
    unique: [usize; 4],
    total: [usize; 4],
    skipped: usize,
}

fn needs_review(c: char) -> bool {
    matches!(c as u32,
        0x00ad|0x061c|0x180b..=0x180f|0x200b..=0x200f|0x202a..=0x202e|
        0x2060..=0x206f|0xfe00..=0xfe0f|0xfeff|0xe0000..=0xe007f|0xe0100..=0xe01ef)
}
fn analyze(
    text: &str,
    primary: impl Fn(char) -> bool,
    fallback: impl Fn(char) -> bool,
) -> Result<Summary> {
    let mut seen = BTreeMap::<char, Hit>::new();
    let mut report = Summary::default();
    let mut line = 1usize;
    let mut column = 0usize;
    let mut was_cr = false;
    for c in text.strip_prefix('\u{feff}').unwrap_or(text).chars() {
        if c == '\0' {
            return Err("NUL in text; export a plain UTF-8 file".into());
        }
        if c == '\n' && was_cr {
            was_cr = false;
            report.skipped += 1;
            continue;
        }
        was_cr = c == '\r';
        if matches!(c, '\r' | '\n' | '\u{85}' | '\u{2028}' | '\u{2029}') {
            line += 1;
            column = 0;
            report.skipped += 1;
            continue;
        }
        column += 1;
        if c.is_control() {
            report.skipped += 1;
            continue;
        }
        let h = seen.entry(c).or_insert_with(|| {
            let class = if needs_review(c) {
                Class::Review
            } else if primary(c) {
                Class::Primary
            } else if fallback(c) {
                Class::Fallback
            } else {
                Class::Missing
            };
            Hit {
                ch: c,
                occurrences: 0,
                line,
                column,
                class,
            }
        });
        h.occurrences += 1;
        if seen.len() > MAX_UNIQUE {
            return Err("Over 65,536 distinct characters".into());
        }
    }
    if seen.is_empty() {
        return Err("No characters to check".into());
    }
    for (_, h) in seen {
        report.unique[h.class as usize] += 1;
        report.total[h.class as usize] += h.occurrences;
        if h.class != Class::Primary {
            report.details.push(h)
        }
    }
    report.details.sort_by_key(|h| (h.class, h.line, h.column));
    Ok(report)
}
impl Summary {
    fn flagged(&self) -> bool {
        self.total[0] > 0 || self.total[1] > 0
    }
    fn print(&self, c: &Options, w: &mut impl Write) -> io::Result<()> {
        let omitted = self.details.len().saturating_sub(c.limit);
        let details = self.details.iter().take(c.limit);
        let (missing, review, fallback, primary) =
            (self.total[0], self.total[1], self.total[2], self.total[3]);
        let distinct = self.unique.iter().sum::<usize>();
        if c.json {
            write!(w,"{{\"fonts\":{},\"primary\":{primary},\"fallback\":{fallback},\"missing\":{missing},\"review\":{review},\"skipped\":{},\"distinct\":{distinct},\"findings\":[",c.paths.len()-1,self.skipped)?;
            for (i, h) in details.enumerate() {
                if i > 0 {
                    write!(w, ",")?
                }
                write!(w,"{{\"code\":\"U+{:04X}\",\"status\":\"{}\",\"count\":{},\"line\":{},\"column\":{}}}",h.ch as u32,h.class.tag(),h.occurrences,h.line,h.column)?;
            }
            writeln!(w, "],\"omitted\":{omitted}}}")
        } else {
            writeln!(w, "FONT PAIR CHECK  /  UNICODE MAPS")?;
            writeln!(
                w,
                "{} font(s)  |  {distinct} distinct characters  |  {} controls skipped",
                c.paths.len() - 1,
                self.skipped
            )?;
            writeln!(w,"Primary {primary}  /  Fallback {fallback}  /  Missing {missing}  /  Review {review}")?;
            for h in details {
                let sample = if h.ch.is_whitespace() || needs_review(h.ch) {
                    String::new()
                } else {
                    h.ch.escape_debug().collect()
                };
                writeln!(
                    w,
                    "{:<9} U+{:04X}  {:>6}x  first {}:{}  {}",
                    h.class.tag(),
                    h.ch as u32,
                    h.occurrences,
                    h.line,
                    h.column,
                    sample
                )?;
            }
            if omitted > 0 {
                writeln!(
                    w,
                    "{omitted} more distinct findings. Increase --limit for more detail."
                )?
            }
            if missing > 0 {
                writeln!(
                    w,
                    "Try another font for missing characters, then run again."
                )?
            }
            if review > 0 {
                writeln!(
                    w,
                    "Review joiners, selectors or formatting marks in the final design."
                )?
            }
            writeln!(
                w,
                "Code points only. Shaping, artwork and final layout are not verified."
            )
        }
    }
}
fn run() -> Result<bool> {
    let Some(c) = options(env::args_os().skip(1))? else {
        return Ok(false);
    };
    let bytes = if c.paths[0] == Path::new("-") {
        read_limited(io::stdin().lock(), MAX_TEXT)
    } else {
        local(&c.paths[0], MAX_TEXT)
    }
    .map_err(|e| format!("Text: {e}"))?;
    let text = std::str::from_utf8(&bytes).map_err(|_| "Text is not UTF-8")?;
    let p_data = local(&c.paths[1], MAX_FONT).map_err(|e| format!("Primary: {e}"))?;
    let p = Font::parse(&p_data, c.primary_index).map_err(|e| format!("Primary: {e}"))?;
    let f_data = c
        .paths
        .get(2)
        .map(|path| local(path, MAX_FONT))
        .transpose()
        .map_err(|e| format!("Fallback: {e}"))?;
    let f = f_data
        .as_deref()
        .map(|data| Font::parse(data, c.fallback_index.unwrap_or(0)))
        .transpose()
        .map_err(|e| format!("Fallback: {e}"))?;
    let report = analyze(
        text,
        |ch| p.contains(ch),
        |ch| f.as_ref().is_some_and(|font| font.contains(ch)),
    )?;
    let mut w = io::BufWriter::new(io::stdout().lock());
    report
        .print(&c, &mut w)
        .and_then(|_| w.flush())
        .map_err(|_| "Output write failed")?;
    Ok(report.flagged())
}
fn main() -> ExitCode {
    match run() {
        Ok(flag) => ExitCode::from(u8::from(flag)),
        Err(e) => {
            eprintln!("font-pair-check: {e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn position_and_count() {
        let r = analyze("\u{feff}AaAa\r\nββ\n猫", |c| c.is_ascii(), |c| c == 'β').unwrap();
        assert_eq!(r.total, [1, 0, 2, 4]);
        assert_eq!(r.unique, [1, 0, 1, 2]);
        assert_eq!(r.details[0].ch, '猫');
        assert_eq!((r.details[0].line, r.details[0].column), (3, 1));
        assert_eq!(r.details[1].occurrences, 2);
        assert!(r.flagged());
    }
    #[test]
    fn position_counts_scalars() {
        let r = analyze("😁\tx", |c| c != 'x', |_| false).unwrap();
        assert_eq!(r.details[0].column, 3);
        assert_eq!(r.skipped, 1);
    }
    #[test]
    fn sequence_review() {
        let r = analyze("🌈\u{200d}🌤\u{fe0f}", |_| true, |_| false).unwrap();
        assert_eq!(r.total, [0, 2, 0, 2]);
        assert!(r.flagged());
    }
    #[test]
    fn fallback_is_not_an_error() {
        let r = analyze("A  A", |c| c == 'A', |c| c == ' ').unwrap();
        assert!(!r.flagged());
        assert_eq!(r.total, [0, 0, 2, 2])
    }
    #[test]
    fn refuses_bad_inputs() {
        for text in ["\t\n", "\0", ""] {
            assert!(analyze(text, |_| true, |_| true).is_err())
        }
        assert!(read_limited(io::repeat(b'x'), MAX_TEXT).is_err());
        assert!(Font::parse(b"not a font", 0).is_err());
    }
}
