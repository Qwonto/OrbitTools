mod audit;
mod csv;

use audit::{audit, Rules};
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::ExitCode;

const MAX_BYTES: usize = 32 * 1024 * 1024;
const HELP: &str = "CSV Contract / проверка таблицы до импорта

  csv-contract INPUT [--against REFERENCE] [--required COLUMN] [--key COLUMN]
                     [--delimiter comma|semicolon|tab|pipe] [--any-order] [--json]

INPUT              Файл UTF-8 или - для stdin.
--against PATH     Сравнить с заголовком эталона (файл или -).
--required NAME    Проверить, что колонка заполнена. Можно повторять.
--key NAME         Проверить отсутствие пустых и повторяющихся ключей.
--any-order        Разрешить другой порядок колонок при сравнении.
--delimiter TYPE   Фиксированный разделитель обоих файлов вместо определения.
--json             Отчёт в JSON без значений ячеек; ошибки чтения идут в stderr.

Пример: csv-contract export.csv --against baseline.csv --key id --required region
Без эталона проверяются структура файла и заданные правила.
Коды: 0 — замечаний нет, 1 — обнаружены отклонения, 2 — неверный ввод или ошибка.";

fn read_data(reader: impl Read) -> Result<String, String> {
    let mut buffer = Vec::new();
    reader
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut buffer)
        .map_err(|e| e.to_string())?;
    if buffer.len() > MAX_BYTES {
        return Err("Превышено ограничение в 32 МиБ.".into());
    }
    if buffer.contains(&0) {
        return Err("Найден NUL. Нужен текстовый CSV в UTF-8.".into());
    }
    let mut text = String::from_utf8(buffer).map_err(|_| "Ожидается UTF-8 (можно с BOM).")?;
    if text.starts_with('\u{feff}') {
        text.drain(..3);
    }
    Ok(text)
}

fn load(path: &Path) -> Result<String, String> {
    if path == Path::new("-") {
        return read_data(io::stdin().lock());
    }
    let meta = path.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("Укажите обычный файл.".into());
    }
    if meta.len() > MAX_BYTES as u64 {
        return Err("Файл больше 32 МиБ.".into());
    }
    read_data(File::open(path).map_err(|e| e.to_string())?)
}

fn value(args: &mut impl Iterator<Item = OsString>, opt: &str) -> Result<OsString, String> {
    let s = args
        .next()
        .ok_or_else(|| format!("{opt}: укажите значение."))?;
    if s.is_empty() || s.to_string_lossy().starts_with("--") {
        return Err(format!("{opt}: укажите значение."));
    }
    Ok(s)
}

fn field(args: &mut impl Iterator<Item = OsString>, opt: &str) -> Result<String, String> {
    let s = value(args, opt)?
        .into_string()
        .map_err(|_| "Неверная кодировка аргумента.")?;
    if s.len() > 256 || s.trim().is_empty() {
        return Err("Поле должно иметь непустое имя не длиннее 256 байт.".into());
    }
    Ok(s)
}

fn run() -> Result<(u8, String), String> {
    let mut args = std::env::args_os().skip(1).peekable();
    if args.peek().is_none() {
        return Ok((2, HELP.into()));
    }
    let mut input = None;
    let mut reference = None;
    let mut rules = Rules::default();
    let mut json = false;
    let mut positional = false;
    while let Some(arg) = args.next() {
        match if positional { None } else { arg.to_str() } {
            Some("--help" | "-h") => return Ok((0, HELP.into())),
            Some("--version" | "-V") => {
                return Ok((
                    0,
                    concat!("csv-contract ", env!("CARGO_PKG_VERSION")).into(),
                ))
            }
            Some("--") => positional = true,
            Some("--against") if reference.is_none() => {
                reference = Some(value(&mut args, "--against")?)
            }
            Some("--key") if rules.key.is_none() => rules.key = Some(field(&mut args, "--key")?),
            Some("--required") if rules.required.len() < 64 => {
                rules.required.push(field(&mut args, "--required")?)
            }
            Some("--delimiter") if rules.delimiter.is_none() => {
                rules.delimiter = Some(csv::parse_delimiter(&field(&mut args, "--delimiter")?)?)
            }
            Some("--any-order") => rules.any_order = true,
            Some("--json") => json = true,
            Some(s) if s.starts_with('-') && s != "-" => {
                return Err("Неизвестный или повторный параметр. См. --help.".into())
            }
            _ if input.is_none() => input = Some(arg),
            _ => return Err("Нужен один входной файл. Эталон задаётся через --against.".into()),
        }
    }
    let input = input.ok_or("Укажите файл или - для stdin.")?;
    if input == "-" && reference.as_deref() == Some(std::ffi::OsStr::new("-")) {
        return Err("stdin нельзя использовать дважды.".into());
    }
    if reference.is_none() && rules.any_order {
        return Err("--any-order требует --against.".into());
    }
    let reference = reference
        .as_ref()
        .map(|p| load(Path::new(p)))
        .transpose()
        .map_err(|e| format!("Эталон: {e}"))?;
    let input = load(Path::new(&input))?;
    let report = audit(&input, reference.as_deref(), rules)?;
    Ok((u8::from(!report.clean()), report.display(json)))
}

fn main() -> ExitCode {
    match run() {
        Ok((code, out)) => {
            if writeln!(io::stdout().lock(), "{out}").is_err() {
                return ExitCode::from(2);
            }
            ExitCode::from(code)
        }
        Err(e) => {
            let _ = writeln!(io::stderr().lock(), "CSV Contract: {e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bom_and_encoding() {
        assert_eq!(read_data(&b"\xef\xbb\xbfid"[..]).unwrap(), "id");
        assert!(read_data(&b"\0f\0"[..]).is_err());
        assert!(read_data(&b"\x80"[..]).is_err());
    }
    #[test]
    fn too_large_does_not_get_a_partial_pass() {
        assert!(read_data(io::repeat(b'y')).is_err());
    }
}
