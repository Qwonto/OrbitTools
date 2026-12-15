mod table;

use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::io::{self, IsTerminal, Read, Write};
use std::path::Path;
use std::process::ExitCode;
use table::{Alignment, Options, MAX_BYTES};

const HELP: &str = "Orbit / Paste Table 0.1.0 — UTF-8 spreadsheet text to GitHub Markdown

  paste-table [OPTIONS] [INPUT.tsv|-] [--output NEW.md]
  paste-table notes.tsv --output report.md
  paste-table --delimiter semicolon --align left,right data.csv

  --delimiter tab|comma|semicolon|pipe    Default tab; no auto-detection
  --literal                              Treat double quotes as data
  --no-header                            Add generic column names
  --lang en|ru                           Language of generated column names
  --align auto|left|center|right         One value or column list: l,c,r,a
  --output FILE                          New .md, .markdown or .txt, never overwrite
  --help-ru                              Инструкция по-русски

No input or - reads stdin; no output or - writes stdout. Fields may be wrapped
in double quotes; double an internal quote. Every row must have the same width.
Multiline cells show ↵; tabs show ⇥. Plain text, not live HTML, links or formulas.
Limits: 2 MiB UTF-8 / 5,000 rows / 80 columns / 100,000 cells / 64 KiB per cell.";

const HELP_RU: &str = "Orbit / Paste Table 0.1.0 — из текста таблицы в Markdown для GitHub

  paste-table [ПАРАМЕТРЫ] [ВХОД.tsv|-] [--output НОВЫЙ.md]
  paste-table notes.tsv --output report.md
  paste-table --delimiter semicolon --align left,right data.csv

  --delimiter tab|comma|semicolon|pipe    Разделитель, по умолчанию табуляция
  --literal                              Кавычки считаются обычным текстом
  --no-header                            Добавить названия столбцов
  --lang en|ru                           Язык добавленных названий
  --align auto|left|center|right         Одно значение или список: l,c,r,a
  --output ФАЙЛ                         Новый .md, .markdown или .txt без перезаписи

Без файла или с «-» читается stdin, результат по умолчанию идёт в stdout.
Внутри двойных кавычек удвойте кавычку. Все строки должны иметь одинаковое
число полей. Перенос в ячейке обозначается ↵, табуляция ⇥. Разметка и формулы
показываются текстом. Только UTF-8, до 2 МиБ / 5000 строк / 80 столбцов /
100 000 ячеек / 64 КиБ на ячейку.";

#[derive(Default)]
struct Job {
    input: Option<String>,
    output: Option<String>,
    options: Options,
}

fn parse_args(args: Vec<String>) -> Result<Job, String> {
    let mut job = Job::default();
    let mut seen = BTreeSet::new();
    let mut args = args.into_iter();
    let mut positional = false;
    while let Some(opt) = args.next() {
        if positional || opt == "-" || !opt.starts_with('-') {
            if job.input.is_some() {
                return Err("only one input file is accepted".into());
            }
            job.input = Some(opt);
            continue;
        }
        if !seen.insert(opt.clone()) {
            return Err("duplicate option".into());
        }
        let mut val = || args.next().ok_or_else(|| format!("{opt}: missing value"));
        match opt.as_str() {
            "--" => positional = true,
            "--no-header" => job.options.no_header = true,
            "--literal" => job.options.literal = true,
            "--lang" => {
                job.options.russian = match val()?.as_str() {
                    "ru" => true,
                    "en" => false,
                    _ => return Err("--lang: expected en or ru".into()),
                }
            }
            "--delimiter" => {
                job.options.delimiter = match val()?.as_str() {
                    "tab" => '\t',
                    "comma" => ',',
                    "semicolon" => ';',
                    "pipe" => '|',
                    _ => return Err("--delimiter: expected tab, comma, semicolon or pipe".into()),
                }
            }
            "--align" => job.options.alignment = Alignment::from_spec(&val()?)?,
            "--output" => {
                let v = val()?;
                if v != "-" {
                    let ext = Path::new(&v)
                        .extension()
                        .and_then(|s| s.to_str())
                        .unwrap_or("");
                    if !["md", "markdown", "txt"]
                        .iter()
                        .any(|e| ext.eq_ignore_ascii_case(e))
                    {
                        return Err("--output: expected .md, .markdown or .txt".into());
                    }
                    job.output = Some(v);
                }
            }
            _ => return Err("unknown option; use --help".into()),
        }
    }
    Ok(job)
}

fn read_source(source: impl Read) -> Result<String, String> {
    let mut bytes = Vec::new();
    source
        .take((MAX_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("input: {e}"))?;
    if bytes.len() > MAX_BYTES {
        return Err("input exceeds 2 MiB".into());
    }
    String::from_utf8(bytes)
        .map_err(|_| "input must be UTF-8, not UTF-16 or a binary spreadsheet".into())
}

fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os()
        .skip(1)
        .map(|s| {
            s.into_string()
                .map_err(|_| "use Unicode arguments".to_string())
        })
        .collect::<Result<_, _>>()?;
    let help = match args.as_slice() {
        [] if io::stdin().is_terminal() => Some(HELP),
        [s] if s == "--help" || s == "-h" => Some(HELP),
        [s] if s == "--help-ru" => Some(HELP_RU),
        [s] if s == "--version" => Some(concat!("paste-table ", env!("CARGO_PKG_VERSION"))),
        _ => None,
    };
    if let Some(msg) = help {
        return writeln!(io::stdout().lock(), "{msg}").map_err(|e| e.to_string());
    }
    let job = parse_args(args)?;
    let source = match job.input.as_deref() {
        None | Some("-") => read_source(io::stdin().lock())?,
        Some(path) => {
            // Reject ordinary non-file paths (in particular unattended named pipes)
            // before a blocking open. Check the actual handle again after opening.
            let info = std::fs::metadata(path).map_err(|e| format!("cannot inspect input: {e}"))?;
            if !info.is_file() {
                return Err("input path must point to a regular file; use - for stdin".into());
            }
            if info.len() > MAX_BYTES as u64 {
                return Err("input exceeds 2 MiB".into());
            }
            let file = File::open(path).map_err(|e| format!("cannot open input: {e}"))?;
            if !file.metadata().map_err(|e| e.to_string())?.is_file() {
                return Err("input path must point to a regular file; use - for stdin".into());
            }
            read_source(file)?
        }
    };
    // Validate and render everything before creating any output or writing a partial table.
    let markdown = table::convert(&source, &job.options)?;
    match job.output {
        Some(file) => {
            let mut handle = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(file)
                .map_err(|e| format!("cannot create new output: {e}"))?;
            handle
                .write_all(markdown.as_bytes())
                .and_then(|_| handle.flush())
                .map_err(|e| format!("output may be incomplete: {e}"))
        }
        None => {
            let mut handle = io::stdout().lock();
            handle
                .write_all(markdown.as_bytes())
                .and_then(|_| handle.flush())
                .map_err(|e| e.to_string())
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let _ = writeln!(io::stderr(), "paste-table: {e}");
            ExitCode::from(2)
        }
    }
}
