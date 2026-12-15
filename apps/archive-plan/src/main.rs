#![forbid(unsafe_code)]
//! Offline preflight. Listed names are only strings, never paths to open.
mod zip;
use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_RECORDS: usize = 100_000;
const MAX_COMPONENTS: usize = 250_000;
const MAX_RECORD_BYTES: usize = 32_768;
const HELP: &str = r#"Orbit / Archive Plan  0.1.0
Check a ZIP's listed names or a path list before a Windows handoff.

archive-plan [--json] [--limit N] [--root C:\Drop] [--zip | --list | -0] INPUT

INPUT     .zip file, UTF-8 list (one relative path per line), or - for stdin
--zip     inspect a standard ZIP central directory, no extraction
--list    force text mode even for a file named .zip
-0        use NUL-separated UTF-8 names, e.g. git ls-files -z
--root    model a local Windows destination; default C:\ (no disk access)
--limit   show 1..1000 findings (default 60); totals always cover all entries
--json    emit machine-readable results; failures go to stderr
--        end options for a filename starting with a dash

An ending / or \ marks a directory. Only the explicit input is opened.
Exit 0 no listed issues; 1 review; 2 input error. Not an extraction safety check."#;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Text,
    Nul,
    Zip,
}
struct Config {
    mode: Mode,
    input: PathBuf,
    json: bool,
    limit: usize,
    root_units: usize,
}
type Result<T> = std::result::Result<T, String>;

fn root_units(root: &str) -> Result<usize> {
    let b = root.as_bytes();
    if b.len() < 3 || !b[0].is_ascii_alphabetic() || b[1] != b':' || !matches!(b[2], b'/' | b'\\') {
        return Err(r"--root requires a local absolute path such as C:\Drop".into());
    }
    let tail = &root[3..];
    if !tail.is_empty()
        && tail
            .strip_suffix(['/', '\\'])
            .unwrap_or(tail)
            .split(['/', '\\'])
            .any(|s| part_issue(s).is_some())
    {
        return Err("--root contains a problematic folder name".into());
    }
    Ok(root.trim_end_matches(['/', '\\']).encode_utf16().count() + 1)
}

fn parse<I: Iterator<Item = OsString>>(mut args: I) -> Result<Option<Config>> {
    let (mut end, mut json, mut root, mut limit) = (false, false, 3, 60usize);
    let mut input: Option<PathBuf> = None;
    let mut mode = None;
    while let Some(arg) = args.next() {
        if !end {
            match arg.to_str() {
                Some("-h" | "--help") => return Ok(None),
                Some("--") => {
                    end = true;
                    continue;
                }
                Some("--json") => {
                    json = true;
                    continue;
                }
                Some("--zip" | "--list" | "-0") => {
                    if mode.is_some() {
                        return Err("Use only one of --zip, --list or -0".into());
                    }
                    mode = Some(if arg == "--zip" {
                        Mode::Zip
                    } else if arg == "--list" {
                        Mode::Text
                    } else {
                        Mode::Nul
                    });
                    continue;
                }
                Some("--root") => {
                    root = root_units(
                        &args
                            .next()
                            .and_then(|v| v.into_string().ok())
                            .ok_or("Missing destination after --root")?,
                    )?;
                    continue;
                }
                Some("--limit") => {
                    limit = args
                        .next()
                        .and_then(|v| v.into_string().ok()?.parse().ok())
                        .filter(|n| (1..=1000).contains(n))
                        .ok_or("--limit must be 1..1000")?;
                    continue;
                }
                Some(v) if v.starts_with('-') && v != "-" => {
                    return Err("Unknown option; use --help".into())
                }
                _ => {}
            }
        }
        if input.replace(arg.into()).is_some() {
            return Err("Only one input is supported".into());
        }
    }
    let input = input.ok_or("Specify a .zip file, list or - for stdin. Try --help.")?;
    let mode = mode.unwrap_or_else(|| {
        if input
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
        {
            Mode::Zip
        } else {
            Mode::Text
        }
    });
    if mode == Mode::Zip && input == Path::new("-") {
        return Err("ZIP mode requires a seekable file".into());
    }
    Ok(Some(Config {
        mode,
        input,
        json,
        limit,
        root_units: root,
    }))
}

fn text_input(r: impl Read, nul: bool) -> Result<Vec<String>> {
    let mut bytes = Vec::new();
    r.take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Could not read the input list")?;
    if bytes.len() > MAX_BYTES {
        return Err("List exceeds 8 MiB".into());
    }
    let s = std::str::from_utf8(&bytes).map_err(|_| "Expected UTF-8 input")?;
    let s = if nul {
        s
    } else {
        s.strip_prefix('\u{feff}').unwrap_or(s)
    };
    let sep = if nul { '\0' } else { '\n' };
    let mut names = Vec::new();
    for raw in s.split_inclusive(sep) {
        let name = match raw.strip_suffix(sep) {
            Some(line) if !nul => line.strip_suffix('\r').unwrap_or(line),
            Some(line) => line,
            None => raw,
        };
        if names.len() >= MAX_RECORDS {
            return Err("More than 100,000 records".into());
        }
        if name.len() > MAX_RECORD_BYTES {
            return Err("A path exceeds 32,768 bytes".into());
        }
        names.push(name.to_string());
    }
    Ok(names)
}

fn entries(c: &Config) -> Result<Vec<String>> {
    if c.input == Path::new("-") {
        return text_input(io::stdin().lock(), c.mode == Mode::Nul);
    }
    if !c.input.is_file() {
        return Err("Input must be an existing regular file".into());
    }
    let file = File::open(&c.input).map_err(|_| "Cannot open the selected input")?;
    match c.mode {
        Mode::Zip => zip::names(file),
        _ => text_input(file, c.mode == Mode::Nul),
    }
}

fn device(s: &str) -> bool {
    let stem = s
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "NUL" | "AUX" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let tail = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    matches!(
        tail,
        Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
    )
}

fn part_issue(s: &str) -> Option<&'static str> {
    if s.is_empty() {
        Some("EMPTY_SEGMENT")
    } else if s == "." || s == ".." {
        Some("DOT_SEGMENT")
    } else if s.chars().any(|c| c < ' ' || r#"<>:"|?*"#.contains(c)) {
        Some("INVALID_CHAR")
    } else if s.ends_with([' ', '.']) {
        Some("TRAILING_DOT_SPACE")
    } else if device(s) {
        Some("RESERVED_DEVICE")
    } else if s.encode_utf16().count() > 255 {
        Some("LONG_COMPONENT")
    } else {
        None
    }
}

#[derive(Default)]
struct Report {
    rows: usize,
    longest: usize,
    by_kind: BTreeMap<&'static str, usize>,
    samples: Vec<Finding>,
    total: usize,
    limit: usize,
}
struct Finding {
    row: usize,
    code: &'static str,
    other: Option<usize>,
}
impl Report {
    fn flag(&mut self, row: usize, code: &'static str, other: Option<usize>) {
        self.total += 1;
        *self.by_kind.entry(code).or_default() += 1;
        if self.samples.len() < self.limit {
            self.samples.push(Finding { row, code, other });
        }
    }
}

struct Node<'a> {
    id: usize,
    label: &'a str,
    first: usize,
    file: Option<usize>,
    dir: Option<usize>,
    declared_dir: Option<usize>,
}
fn audit(names: &[String], root: usize, limit: usize) -> Result<Report> {
    if names.is_empty() {
        return Err("No path records to inspect".into());
    }
    let mut r = Report {
        rows: names.len(),
        limit,
        ..Default::default()
    };
    let mut tree = BTreeMap::new();
    let mut components = 0;
    for (idx, raw) in names.iter().enumerate() {
        let row = idx + 1;
        if raw.is_empty() {
            r.flag(row, "EMPTY_RECORD", None);
            continue;
        }
        if raw.starts_with(['/', '\\'])
            || (raw.as_bytes().get(1) == Some(&b':') && raw.as_bytes()[0].is_ascii_alphabetic())
        {
            r.flag(row, "ABSOLUTE_OR_DRIVE", None);
            continue;
        }
        let is_dir = raw.ends_with(['/', '\\']);
        let path = raw.strip_suffix(['/', '\\']).unwrap_or(raw);
        let units = path.encode_utf16().count();
        r.longest = r.longest.max(units);
        if root + units >= 260 {
            r.flag(row, "LEGACY_PATH", None)
        }
        let mut parts = path.split(['/', '\\']).peekable();
        let mut parent = 0;
        let mut alias_reported = false;
        while let Some(part) = parts.next() {
            components += 1;
            if components > MAX_COMPONENTS {
                return Err("Over 250,000 path components".into());
            }
            if let Some(issue) = part_issue(part) {
                r.flag(row, issue, None);
                if matches!(issue, "DOT_SEGMENT" | "EMPTY_SEGMENT") {
                    break;
                }
            }
            // Conservative model, not an NTFS case mapping table.
            let key = part.trim_end_matches([' ', '.']).to_uppercase();
            if key.is_empty() {
                break;
            }
            let is_last = parts.peek().is_none();
            let next = tree.len() + 1;
            let n = tree.entry((parent, key)).or_insert(Node {
                id: next,
                label: part,
                first: row,
                file: None,
                dir: None,
                declared_dir: None,
            });
            if !is_last || is_dir {
                if let Some(prev) = n.file {
                    r.flag(row, "FILE_DIR_CONFLICT", Some(prev))
                }
                if n.label != part && !alias_reported {
                    r.flag(row, "FOLDER_ALIAS", Some(n.first));
                    alias_reported = true;
                }
                n.dir.get_or_insert(row);
                if is_last {
                    if let Some(prev) = n.declared_dir {
                        r.flag(row, "DUPLICATE_FOLDER", Some(prev))
                    }
                    n.declared_dir.get_or_insert(row);
                }
            } else {
                if let Some(prev) = n.dir {
                    r.flag(row, "FILE_DIR_CONFLICT", Some(prev))
                }
                if let Some(prev) = n.file {
                    r.flag(row, "FILE_COLLISION", Some(prev))
                }
                n.file.get_or_insert(row);
            }
            parent = n.id;
        }
    }
    Ok(r)
}

// One quoted string for JSON and terminal display. Escape terminal/bidi controls.
fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control()
                || matches!(c as u32,0x061c|0x200b..=0x200f|0x2028..=0x202e|0x2066..=0x2069|0xfeff) =>
            {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
fn render(
    r: &Report,
    names: &[String],
    root: usize,
    json: bool,
    w: &mut impl Write,
) -> io::Result<()> {
    let omitted = r.total - r.samples.len();
    let length = if r.longest == 0 { 0 } else { root + r.longest };
    if json {
        write!(
            w,
            "{{\"records\":{},\"flags\":{},\"max_joined_utf16\":{},\"counts\":{{",
            r.rows, r.total, length
        )?;
        for (i, (code, n)) in r.by_kind.iter().enumerate() {
            if i > 0 {
                write!(w, ",")?
            }
            write!(w, "\"{code}\":{n}")?;
        }
        write!(w, "}},\"findings\":[")?;
        for (i, f) in r.samples.iter().enumerate() {
            if i > 0 {
                write!(w, ",")?
            }
            write!(
                w,
                "{{\"record\":{},\"code\":\"{}\",\"other\":{},\"path\":{}}}",
                f.row,
                f.code,
                f.other.map(|n| n.to_string()).unwrap_or("null".into()),
                quote(&names[f.row - 1])
            )?;
        }
        writeln!(w, "],\"omitted\":{omitted}}}")
    } else {
        writeln!(w, "ARCHIVE PLAN  /  WINDOWS HANDOFF")?;
        writeln!(
            w,
            "{} records  |  {} flags  |  longest joined path: {} UTF-16 units",
            r.rows, r.total, length
        )?;
        for f in &r.samples {
            let prev = f.other.map(|n| format!(" (see #{n})")).unwrap_or_default();
            writeln!(
                w,
                "#{:<5} {:<20} {}{}",
                f.row,
                f.code,
                quote(&names[f.row - 1]),
                prev
            )?;
        }
        if omitted > 0 {
            writeln!(w, "{omitted} more flags; use --limit for more detail.")?
        }
        if length >= 260 {
            if r.longest <= 256 {
                writeln!(w,"For legacy tools use a root of at most {} UTF-16 units including the final separator.",259-r.longest)?
            } else {
                writeln!(
                    w,
                    "Shorten long names for legacy tools; even a drive root is too long."
                )?
            }
        }
        if r.total == 0 {
            writeln!(
                w,
                "No listed name issues. File data and extraction behavior were not checked."
            )?
        } else {
            writeln!(
                w,
                "Review flagged paths at the source. No listed files were opened or changed."
            )?
        }
        Ok(())
    }
}
fn run() -> Result<bool> {
    let Some(c) = parse(env::args_os().skip(1))? else {
        println!("{HELP}");
        return Ok(false);
    };
    let names = entries(&c)?;
    let report = audit(&names, c.root_units, c.limit)?;
    let mut w = io::BufWriter::new(io::stdout().lock());
    render(&report, &names, c.root_units, c.json, &mut w)
        .and_then(|_| w.flush())
        .map_err(|_| "Output write failed")?;
    Ok(report.total > 0)
}
fn main() -> ExitCode {
    match run() {
        Ok(flag) => ExitCode::from(u8::from(flag)),
        Err(e) => {
            eprintln!("archive-plan: {e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn report(records: &[&str]) -> Report {
        audit(
            &records.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            3,
            100,
        )
        .unwrap()
    }
    #[test]
    fn reserved_devices() {
        for name in [
            "Con",
            "aux.tar.gz",
            "LPT9",
            "Com¹.mp4",
            "Lpt³.zz",
            "nUL   .zip",
            "PRN",
            ".not/COM1",
        ] {
            assert_eq!(
                report(&[name]).by_kind.get("RESERVED_DEVICE"),
                Some(&1),
                "{name}"
            )
        }
        for name in ["LPT0", "COM10", "CONTRACT", "exports/.env", "C++", "My.PRn"] {
            assert_eq!(report(&[name]).total, 0, "{name}")
        }
    }
    #[test]
    fn path_syntax() {
        let r = report(&[
            "",
            "../foo",
            "a//b",
            "a/./b",
            r#"\\host\share"#,
            "D:relative",
            "/absolute",
            r#"dir\file:x"#,
            "a?",
            "ok. ",
            "a\tb",
        ]);
        for (c, n) in [
            ("ABSOLUTE_OR_DRIVE", 3),
            ("INVALID_CHAR", 3),
            ("DOT_SEGMENT", 2),
            ("EMPTY_SEGMENT", 1),
            ("EMPTY_RECORD", 1),
            ("TRAILING_DOT_SPACE", 1),
        ] {
            assert_eq!(r.by_kind.get(c), Some(&n), "{c}");
        }
    }
    #[test]
    fn collision_model() {
        let r = report(&["A/a", "A/", "A/b", "A\\a", "A/b.", "a/z", "A/"]);
        assert_eq!(r.by_kind["FILE_COLLISION"], 2);
        assert_eq!(r.by_kind["FOLDER_ALIAS"], 1);
        assert_eq!(r.by_kind["DUPLICATE_FOLDER"], 1);
        assert_eq!(r.by_kind["TRAILING_DOT_SPACE"], 1);
        assert_eq!(r.samples[0].other, Some(1));
    }
    #[test]
    fn file_and_dir_in_both_orders() {
        for rows in [["a", "a/b"], ["a/b", "a"], ["a/", "a"], ["a", "a/"]] {
            assert_eq!(report(&rows).by_kind["FILE_DIR_CONFLICT"], 1);
        }
    }
    #[test]
    fn length_in_utf16_not_utf8() {
        let s = "🦊".repeat(128);
        let r = report(&[&s]);
        assert_eq!(r.longest, 256);
        assert_eq!(r.total, 1);
        assert_eq!(r.by_kind["LONG_COMPONENT"], 1);
        assert_eq!(audit(&[s], 4, 10).unwrap().by_kind["LEGACY_PATH"], 1);
        assert_eq!(root_units(r"C:\").unwrap(), 3);
        assert_eq!(root_units(r"C:\A\").unwrap(), 5);
        assert!(root_units("relative").is_err());
    }
    #[test]
    fn bounds_and_escapes() {
        assert_eq!(quote("\u{202e}\n\u{0}\"\\"), r#""\u202e\u000a\u0000\"\\""#);
        let r = audit(&["bad*".to_string(), "nul".to_string()], 3, 1).unwrap();
        assert_eq!((r.total, r.samples.len()), (2, 1));
        assert!(text_input(io::repeat(b'a'), false).is_err());
        assert!(text_input(&[0xff][..], false).is_err());
        assert!(audit(&[], 3, 1).is_err());
    }
    #[test]
    fn bom_crlf_and_nul() {
        assert_eq!(
            text_input("\u{feff}a\r\nb \r\n".as_bytes(), false).unwrap(),
            ["a", "b "]
        );
        assert_eq!(text_input(&b"x\nx\0b\0"[..], true).unwrap(), ["x\nx", "b"]);
        assert_eq!(text_input(&b"x\r"[..], false).unwrap(), ["x\r"]);
    }
}
