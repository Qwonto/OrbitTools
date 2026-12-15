//! Audit README image references against names, never by opening image targets.
#![forbid(unsafe_code)]
mod inventory;
mod markdown;
use inventory::{Inventory, Verdict};
use std::{
    env,
    ffi::OsString,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

const HELP: &str = r#"markdown-assets | Check README images against an inventory

  markdown-assets README.md --files paths.txt [--base docs/manual]
  git ls-files -z | markdown-assets README.md --files -

  --files FILE    UTF-8 repository paths, one per line or separated by NUL.
                  Use forward slashes. A dash reads the inventory from stdin.
  --base DIR      Folder of the Markdown relative to the inventory root.
                  Default: . (root). Not inferred from the Markdown filename.
  -h, --help      Show this guide. Use --version to print the version.

Only the two specified inputs are read; URLs and image files are never opened.
Supports single-line ![alt](url), image references, and simple quoted <img src>.
Exit: 0 no findings, 1 review findings, 2 invalid input or incomplete scan.
"#;
const MAX_DOC: u64 = 4 * 1024 * 1024;
const MAX_LIST: u64 = 16 * 1024 * 1024;
const SHOW: usize = 100;
type Result<T> = std::result::Result<T, String>;

struct Options {
    doc: PathBuf,
    list: PathBuf,
    base: String,
}
fn parse_options(args: Vec<OsString>) -> Result<Options> {
    let mut args = args.into_iter();
    let mut doc = None;
    let mut list = None;
    let mut base = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--files") if list.is_none() => {
                list = Some(PathBuf::from(
                    args.next().ok_or("Missing inventory filename.")?,
                ));
            }
            Some("--base") if base.is_none() => {
                base = Some(
                    args.next()
                        .ok_or("Missing base directory.")?
                        .into_string()
                        .map_err(|_| "Base must be UTF-8.")?,
                );
            }
            Some(value) if value.starts_with('-') => {
                return Err("Unknown or repeated option. Use --help.".into())
            }
            _ if doc.is_none() => doc = Some(PathBuf::from(arg)),
            _ => return Err("Expected one Markdown document. Use --help.".into()),
        }
    }
    Ok(Options {
        doc: doc.ok_or("Provide a Markdown file.")?,
        list: list.ok_or("Provide --files paths.txt or --files -.")?,
        base: base.unwrap_or_else(|| ".".into()),
    })
}

fn read_utf8(reader: impl Read, limit: u64, role: &str) -> Result<String> {
    let mut buf = Vec::new();
    reader
        .take(limit + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Cannot read {role}: {e}"))?;
    if buf.len() as u64 > limit {
        return Err(format!("{role} exceeds {} MiB.", limit / 1024 / 1024));
    }
    let mut text = String::from_utf8(buf).map_err(|_| format!("{role} must be UTF-8."))?;
    if text.starts_with('\u{feff}') {
        text.drain(..3);
    }
    Ok(text)
}
fn read_file(path: &Path, limit: u64, role: &str) -> Result<String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("Cannot inspect {role}: {e}"))?;
    if !meta.file_type().is_file() {
        return Err(format!(
            "Use a regular file for {role}, not a link or directory."
        ));
    }
    if meta.len() > limit {
        return Err(format!("{role} exceeds {} MiB.", limit / 1024 / 1024));
    }
    let reader = File::open(path).map_err(|e| format!("Cannot open {role}: {e}"))?;
    read_utf8(reader, limit, role)
}

fn short(name: &str) -> String {
    let mut text: String = name.chars().take(180).collect();
    if text.len() != name.len() {
        text.push('…');
    }
    text
}
#[derive(Default)]
struct Audit {
    ok: usize,
    external: usize,
    missing: usize,
    case: usize,
    ambiguous: usize,
    unsafe_count: usize,
    review: usize,
    details: Vec<String>,
}
impl Audit {
    fn issues(&self) -> usize {
        self.missing + self.case + self.ambiguous + self.unsafe_count + self.review
    }
    fn print(&self, mut output: impl Write) -> io::Result<()> {
        for line in &self.details {
            writeln!(output, "{line}")?;
        }
        if self.issues() > SHOW {
            writeln!(
                output,
                "... {} additional findings not shown.",
                self.issues() - SHOW
            )?;
        }
        writeln!(
            output,
            "Checked: {} exact | {} missing | {} case | {} ambiguous",
            self.ok, self.missing, self.case, self.ambiguous
        )?;
        writeln!(
            output,
            "Skipped: {} external | {} unsafe | {} review",
            self.external, self.unsafe_count, self.review
        )?;
        if self.issues() + self.ok + self.external == 0 {
            writeln!(output, "No supported image occurrences found.")?;
        }
        Ok(())
    }
}
fn audit(doc: &str, inventory: &Inventory<'_>) -> Result<Audit> {
    let mut report = Audit::default();
    for img in markdown::parse(doc)? {
        let detail = match img.target {
            Err(why) => {
                report.review += 1;
                format!("REVIEW  {why}")
            }
            Ok(path) => match inventory.check(&path) {
                Verdict::Present => {
                    report.ok += 1;
                    continue;
                }
                Verdict::External => {
                    report.external += 1;
                    continue;
                }
                Verdict::Unsafe(why) => {
                    report.unsafe_count += 1;
                    format!("UNSAFE  {why}")
                }
                Verdict::Missing(name) => {
                    report.missing += 1;
                    format!("MISSING {}", short(&name))
                }
                Verdict::Case(name, actual) => {
                    report.case += 1;
                    format!("CASE    {} => {}", short(&name), short(actual))
                }
                Verdict::Ambiguous(name) => {
                    report.ambiguous += 1;
                    format!("MULTI   {}", short(&name))
                }
            },
        };
        if report.details.len() < SHOW {
            report.details.push(format!("L{:<5} {detail}", img.line));
        }
    }
    Ok(report)
}
fn run() -> Result<u8> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.is_empty() || args.len() == 1 && (args[0] == "--help" || args[0] == "-h") {
        io::stdout()
            .write_all(HELP.as_bytes())
            .map_err(|e| e.to_string())?;
        return Ok(0);
    }
    if args.len() == 1 && args[0] == "--version" {
        writeln!(
            io::stdout(),
            "markdown-assets {}",
            env!("CARGO_PKG_VERSION")
        )
        .map_err(|e| e.to_string())?;
        return Ok(0);
    }
    let opts = parse_options(args)?;
    let doc = read_file(&opts.doc, MAX_DOC, "Markdown")?;
    let list = if opts.list == Path::new("-") {
        read_utf8(io::stdin().lock(), MAX_LIST, "Inventory")?
    } else {
        read_file(&opts.list, MAX_LIST, "Inventory")?
    };
    let names = Inventory::new(&list, &opts.base)?;
    let result = audit(&doc, &names)?;
    result
        .print(io::stdout().lock())
        .map_err(|e| e.to_string())?;
    Ok(u8::from(result.issues() != 0))
}
fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            let _ = writeln!(io::stderr(), "markdown-assets: {e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_and_utf8_only() {
        assert_eq!(
            read_utf8(&b"\xEF\xBB\xBFhello"[..], 8, "file").unwrap(),
            "hello"
        );
        assert!(read_utf8(&b"1234"[..], 3, "file").is_err());
        assert!(read_utf8(&b"\xFF"[..], 5, "file").is_err());
    }
    #[test]
    fn cap_detail_count_but_not_totals() {
        let names = Inventory::new("x.png", "").unwrap();
        let a = audit(&"![missing](missing.png)\n".repeat(150), &names).unwrap();
        assert_eq!(a.details.len(), 100);
        assert_eq!(a.issues(), 150);
        let mut out = Vec::new();
        a.print(&mut out).unwrap();
        assert!(String::from_utf8(out).unwrap().contains("50 additional"));
    }
    #[test]
    fn no_external_urls_in_report() {
        let names = Inventory::new("a.png\nA.png\n", "").unwrap();
        let report=audit("![a](https://example.org/secret) ![b](a.png) ![c](../blocked) ![d](d.png?token=redact)",&names).unwrap();
        assert_eq!(
            (
                report.external,
                report.ambiguous,
                report.unsafe_count,
                report.missing
            ),
            (1, 1, 1, 1)
        );
        assert!(!report.details.join("").contains("secret"));
        assert!(!report.details.join("").contains("redact"));
    }
}
