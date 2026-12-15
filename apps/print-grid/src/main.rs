//! Print a scale reference, measure its two axes, and generate corrected graph paper.
mod sheet;
use sheet::{Config, Paper};
use std::collections::BTreeSet;
use std::env;
use std::io::{self, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

const HELP: &str = "Orbit / Print Grid 0.1.0 — graph paper with independent axis calibration

  print-grid [OPTIONS] [--output NEW.svg]
  print-grid --grid 5 --output test.svg
  print-grid --measured-x 99.2 --measured-y 100.4 --output corrected.svg

  --paper a4|a3|letter|legal   Paper size (default a4)
  --landscape                  Swap width and height
  --grid MM                    Cell size, 1..50 (default 5)
  --major N                    Emphasize every 2..20 cells (default 5)
  --margin MM                  Page inset, 6..25 (default 12)
  --dots                       Dot grid instead of ruled lines
  --ink blue|graphite|plum     Accent color (default blue)
  --label TEXT                 Up to 20 visible characters
  --measured-x MM              Printed X ruler length, 90..110 (default 100)
  --measured-y MM              Printed Y ruler length, 90..110 (default 100)
  --output NEW.svg             Never overwrite; omit or use - for stdout
  --help-ru                    Инструкция по-русски

Print the uncorrected sheet at 100%, no Fit. Measure center-to-center of the
end ticks of each 100 mm ruler. Regenerate from those two original readings;
verify the new print. No printer access. Not a precision instrument.";

const HELP_RU: &str = "Orbit / Print Grid 0.1.0 — печатная сетка с поправкой по двум осям

  print-grid --grid 5 --output test.svg
  print-grid --measured-x 99,2 --measured-y 100,4 --output corrected.svg

  --paper a4|a3|letter|legal   Формат листа (по умолчанию a4)
  --landscape                  Альбомная ориентация
  --grid ММ                    Шаг 1..50 (обычно 5)
  --major N                    Выделять каждую N-ю линию, 2..20 (обычно 5)
  --margin ММ                  Поля 6..25 (обычно 12)
  --dots                       Точки вместо линий
  --ink blue|graphite|plum     Цвет сетки (по умолчанию blue)
  --label ТЕКСТ                Заголовок до 20 символов
  --measured-x ММ              Длина исходной линейки X, 90..110
  --measured-y ММ              Длина исходной линейки Y, 90..110
  --output НОВЫЙ.svg           Не перезаписывает. Без параметра выводит SVG в stdout.

Распечатайте первый лист в масштабе 100% без подгонки. Измерьте обе линейки
по центрам крайних рисок. Введите оба исходных значения, проверьте новую
печать. Не предназначено для точной метрологии. К принтеру не подключается.";

fn number(s: &str, low: f64, high: f64, opt: &str) -> Result<f64, String> {
    let bad = || format!("{opt}: expected {low}..{high} mm, at most two decimal places");
    if s.len() > 8 {
        return Err(bad());
    }
    let s = s.replace(',', ".");
    let (a, b) = s.split_once('.').unwrap_or((&s, ""));
    if a.is_empty()
        || (b.is_empty() && s.contains('.'))
        || b.len() > 2
        || !a.bytes().chain(b.bytes()).all(|x| x.is_ascii_digit())
    {
        return Err(bad());
    }
    let v: f64 = s.parse().map_err(|_| bad())?;
    if !(low..=high).contains(&v) {
        return Err(bad());
    }
    Ok(v)
}

fn parse(args: Vec<String>) -> Result<(Config, Option<String>), String> {
    let mut cfg = Config::default();
    let mut out = None;
    let mut seen = BTreeSet::new();
    let mut args = args.into_iter();
    while let Some(opt) = args.next() {
        if !seen.insert(opt.clone()) {
            return Err("duplicate option".into());
        }
        let mut val = || args.next().ok_or_else(|| format!("{opt}: missing value"));
        match opt.as_str() {
            "--landscape" => cfg.landscape = true,
            "--dots" => cfg.dots = true,
            "--grid" => cfg.grid = number(&val()?, 1., 50., &opt)?,
            "--margin" => cfg.margin = number(&val()?, 6., 25., &opt)?,
            "--measured-x" => cfg.measured_x = number(&val()?, 90., 110., &opt)?,
            "--measured-y" => cfg.measured_y = number(&val()?, 90., 110., &opt)?,
            "--major" => {
                cfg.major = val()?
                    .parse::<u32>()
                    .ok()
                    .filter(|n| (2..=20).contains(n))
                    .ok_or("--major: expected 2..20")?
            }
            "--paper" => {
                cfg.paper = match val()?.to_ascii_lowercase().as_str() {
                    "a4" => Paper::A4,
                    "a3" => Paper::A3,
                    "letter" => Paper::Letter,
                    "legal" => Paper::Legal,
                    _ => return Err("--paper: choose a4, a3, letter or legal".into()),
                }
            }
            "--ink" => {
                cfg.ink = match val()?.as_str() {
                    "graphite" => sheet::Ink::Graphite,
                    "plum" => sheet::Ink::Plum,
                    "blue" => sheet::Ink::Blue,
                    _ => return Err("--ink: choose blue, graphite or plum".into()),
                }
            }
            "--label" => {
                let v = val()?;
                if v.trim().is_empty() || v.chars().count() > 20 || v.chars().any(|c| {
                    c.is_control() || matches!(c, '\u{061c}'|'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{feff}'|'\u{fffe}'|'\u{ffff}')
                }) { return Err("--label: use 1..20 visible characters, no controls".into()); }
                cfg.label = v;
            }
            "--output" => {
                let file = val()?;
                if file != "-" {
                    if !Path::new(&file)
                        .extension()
                        .and_then(|v| v.to_str())
                        .is_some_and(|s| s.eq_ignore_ascii_case("svg"))
                    {
                        return Err("--output: expected a new .svg file".into());
                    }
                    out = Some(file);
                }
            }
            _ => return Err("unknown option; use --help".into()),
        }
    }
    Ok((cfg, out))
}

fn run() -> Result<(), String> {
    let args: Vec<_> = env::args_os()
        .skip(1)
        .map(|v| {
            v.into_string()
                .map_err(|_| "use Unicode arguments".to_string())
        })
        .collect::<Result<_, _>>()?;
    let help = match args.as_slice() {
        [] if io::stdout().is_terminal() => Some(HELP),
        [s] if s == "--help" || s == "-h" => Some(HELP),
        [s] if s == "--help-ru" => Some(HELP_RU),
        [s] if s == "--version" => Some(concat!("print-grid ", env!("CARGO_PKG_VERSION"))),
        _ => None,
    };
    if let Some(msg) = help {
        return writeln!(io::stdout().lock(), "{msg}").map_err(|e| e.to_string());
    }
    let (cfg, out) = parse(args)?;
    let document = sheet::svg(&cfg);
    match out {
        Some(file) => {
            let mut handle = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(file)
                .map_err(|e| format!("cannot create new output: {e}"))?;
            handle
                .write_all(document.as_bytes())
                .and_then(|_| handle.flush())
                .map_err(|e| format!("output may be incomplete: {e}"))
        }
        None => {
            let mut handle = io::stdout().lock();
            handle
                .write_all(document.as_bytes())
                .and_then(|_| handle.flush())
                .map_err(|e| e.to_string())
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let _ = writeln!(io::stderr(), "print-grid: {e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn options(list: &[&str]) -> Result<(Config, Option<String>), String> {
        parse(list.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn rejects_bad_geometry_before_opening_output() {
        for arg in [
            "0", "-1", "1.000", "NaN", "inf", "1e1", "1,5.0", "5.", "51", "",
        ] {
            assert!(options(&["--grid", arg]).is_err(), "{arg}");
        }
        for args in [
            &["--margin", "26"][..],
            &["--measured-y", "89.9"],
            &["--measured-x", "110.1"],
            &["--major", "1"],
            &["--major", "21"],
            &["--paper", "a0"],
            &["--output", "a.html"],
            &["--grid"],
            &["--dots", "--dots"],
            &["--unknown"],
        ] {
            assert!(options(args).is_err(), "{args:?}");
        }
        assert_eq!(options(&["--grid", "2,54"]).unwrap().0.grid, 2.54);
    }

    #[test]
    fn label_is_data_not_svg() {
        let cfg = options(&["--label", r#"<script>&"'!"#]).unwrap().0;
        let xml = sheet::svg(&cfg);
        assert!(xml.contains("&lt;script&gt;&amp;&quot;&apos;!"));
        assert!(!xml.contains("<script"));
        for bad in [
            " ",
            "123456789012345678901",
            "x\n",
            "a\u{202e}b",
            "\u{ffff}",
        ] {
            assert!(options(&["--label", bad]).is_err());
        }
    }
}
