mod report;
mod sequence;

use sequence::{Catalog, Range, MAX_BYTES};
use std::ffi::OsString;
use std::fs::{self, File, Metadata};
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::ExitCode;

const HELP: &str = "Photo Sequence / аудит нумерации снимков

  photo-sequence FOLDER [--pairs] [--range FIRST..LAST] [--json]
  photo-sequence --list NAMES.txt [--pairs] [--range FIRST..LAST] [--json]

FOLDER              Только имена верхнего уровня. Нет чтения содержимого фото.
--list PATH         Имена по одному в строке, UTF-8. Используйте - для stdin.
--pairs             Для каждого номера искать и RAW, и JPEG.
--range 001..100    Проверить также границы. Один префикс, одна длина номера.
--json              Напечатать все замечания без сокращений.

Пример: photo-sequence --list card.txt --pairs
Коды: 0 — отклонений нет, 1 — нужна проверка, 2 — неверный ввод или ошибка.";

fn is_link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Don't treat junctions and reparse points as regular local files.
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.file_type().is_symlink()
}

fn directory(path: &Path) -> Result<Catalog, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if is_link(&meta) || !meta.is_dir() {
        return Err("Нужна обычная папка, не ссылка. Для списка используйте --list.".into());
    }
    let mut c = Catalog::default();
    for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let Ok(meta) = entry.metadata() else {
            c.skip()?;
            continue;
        };
        if is_link(&meta) {
            c.skip()?;
            continue;
        }
        if meta.is_dir() {
            c.subfolder()?;
            continue;
        }
        if !meta.is_file() {
            c.skip()?;
            continue;
        }
        let name = entry.file_name();
        let Some(text) = name.to_str() else {
            c.skip()?;
            continue;
        };
        c.add(text)?;
    }
    Ok(c)
}

fn list(input: impl Read) -> Result<Catalog, String> {
    let mut data = Vec::new();
    input
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() > MAX_BYTES {
        return Err("Список больше 16 МиБ.".into());
    }
    let text = std::str::from_utf8(&data).map_err(|_| "У списка должна быть кодировка UTF-8.")?;
    let mut c = Catalog::default();
    for line in text.trim_start_matches('\u{feff}').lines() {
        if !line.is_empty() {
            c.add(line)?;
        }
    }
    Ok(c)
}

fn list_from(path: &Path) -> Result<Catalog, String> {
    if path == Path::new("-") {
        return list(io::stdin().lock());
    }
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if is_link(&meta) || !meta.is_file() {
        return Err("Укажите обычный текстовый список.".into());
    }
    list(File::open(path).map_err(|e| e.to_string())?)
}

fn value(args: &mut impl Iterator<Item = OsString>, opt: &str) -> Result<OsString, String> {
    let arg = args
        .next()
        .ok_or_else(|| format!("{opt}: укажите значение."))?;
    if arg.is_empty() || arg.to_string_lossy().starts_with("--") {
        return Err(format!("{opt}: укажите значение."));
    }
    Ok(arg)
}

fn run(out: &mut impl Write) -> Result<u8, String> {
    let mut args = std::env::args_os().skip(1).peekable();
    if args.peek().is_none() {
        writeln!(out, "{HELP}").map_err(|e| e.to_string())?;
        return Ok(2);
    }
    let mut input = None;
    let mut as_list = false;
    let mut pairs = false;
    let mut range = None;
    let mut json = false;
    let mut positional = false;
    while let Some(arg) = args.next() {
        match if positional { None } else { arg.to_str() } {
            Some("--") => positional = true,
            Some("--help" | "-h") => {
                writeln!(out, "{HELP}").map_err(|e| e.to_string())?;
                return Ok(0);
            }
            Some("--version" | "-V") => {
                writeln!(out, concat!("photo-sequence ", env!("CARGO_PKG_VERSION")))
                    .map_err(|e| e.to_string())?;
                return Ok(0);
            }
            Some("--pairs") => pairs = true,
            Some("--range") if range.is_none() => {
                range = Some(Range::parse(
                    &value(&mut args, "--range")?.to_string_lossy(),
                )?);
            }
            Some("--json") => json = true,
            Some("--list") if input.is_none() => {
                input = Some(value(&mut args, "--list")?);
                as_list = true;
            }
            Some(s) if s.starts_with('-') => {
                return Err("Неизвестный параметр. Для stdin: --list -".into())
            }
            _ if input.is_none() => input = Some(arg),
            _ => return Err("Укажите папку ИЛИ список имён, а не оба варианта.".into()),
        }
    }
    let path = input.ok_or("Укажите папку или --list PATH.")?;
    let c = if as_list {
        list_from(Path::new(&path))?
    } else {
        directory(Path::new(&path))?
    };
    let r = c.analyze(pairs, range)?;
    if json {
        report::write_json(out, &r)
    } else {
        report::write_text(out, &r)
    }
    .map_err(|e| e.to_string())?;
    Ok(u8::from(!r.clean()))
}

fn main() -> ExitCode {
    let mut out = io::BufWriter::new(io::stdout().lock());
    match run(&mut out) {
        Ok(code) => {
            if out.flush().is_ok() {
                ExitCode::from(code)
            } else {
                ExitCode::from(2)
            }
        }
        Err(e) => {
            let _ = writeln!(io::stderr().lock(), "Photo Sequence: {e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn handles_bom_and_crlf() {
        let r = list(&b"\xef\xbb\xbfIMG_001.jpg\r\nIMG_001.cr3\r\n"[..])
            .unwrap()
            .analyze(true, None)
            .unwrap();
        assert!(r.clean());
    }
    #[test]
    fn rejects_bad_encoding_and_unbounded_input() {
        assert!(list(&b"\x80"[..]).is_err());
        assert!(list(io::repeat(b'y')).is_err());
    }
}
