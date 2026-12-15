mod diff;
mod manifest;
mod output;

use std::fs::{symlink_metadata, File};
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

const HELP: &str = "Manifest Diff / сравнение двух списков SHA-256

  manifest-diff BEFORE AFTER [--json]

BEFORE и AFTER — два непустых списка SHA-256 в UTF-8. Вместо одного файла
можно передать - для stdin. Поддерживаются строки GNU и OpenSSL.
Содержимое перечисленных файлов НЕ читается и не проверяется.
~  У пути изменился хеш.       -  Путь исчез из списка.
+  Путь появился в списке.    ?  Возможный перенос с уникальным совпадением.
--json  Все различия без сокращений. В обычном режиме видно до 40 записей.

Пример: manifest-diff before.sha256 after.sha256
Коды: 0 — одинаковые списки, 1 — отличия, 2 — неверный ввод или ошибка.";

fn load(path: &Path) -> Result<manifest::Manifest, String> {
    if path == Path::new("-") {
        return manifest::read(io::stdin().lock());
    }
    let metadata = symlink_metadata(path).map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err("Нужен обычный файл списка, не ссылка или папка.".into());
    }
    if metadata.len() > manifest::MAX_BYTES as u64 {
        return Err("Файл больше 16 МиБ.".into());
    }
    manifest::read(File::open(path).map_err(|e| e.to_string())?)
}

fn run(out: &mut impl Write) -> Result<u8, String> {
    let mut json = false;
    let mut positional = false;
    let mut files = Vec::new();
    for arg in std::env::args_os().skip(1) {
        match if positional { None } else { arg.to_str() } {
            Some("--") => positional = true,
            Some("--json") => json = true,
            Some("--help" | "-h") => {
                writeln!(out, "{HELP}").map_err(|e| e.to_string())?;
                return Ok(0);
            }
            Some("--version" | "-V") => {
                writeln!(out, concat!("manifest-diff ", env!("CARGO_PKG_VERSION")))
                    .map_err(|e| e.to_string())?;
                return Ok(0);
            }
            Some(s) if s.starts_with('-') && s != "-" => {
                return Err("Неизвестный параметр. См. --help.".into())
            }
            _ if files.len() < 2 => files.push(arg),
            _ => return Err("Укажите только два файла списка.".into()),
        }
    }
    if files.is_empty() {
        writeln!(out, "{HELP}").map_err(|e| e.to_string())?;
        return Ok(2);
    }
    if files.len() != 2 {
        return Err("Нужны два списка SHA-256: BEFORE и AFTER.".into());
    }
    if files[0] == "-" && files[1] == "-" {
        return Err("stdin нельзя использовать дважды.".into());
    }
    let b = load(Path::new(&files[0])).map_err(|e| format!("BEFORE: {e}"))?;
    let a = load(Path::new(&files[1])).map_err(|e| format!("AFTER: {e}"))?;
    let d = diff::compare(&b, &a);
    if json {
        output::json(out, &d)
    } else {
        output::text(out, &d)
    }
    .map_err(|e| e.to_string())?;
    Ok(u8::from(!d.entries.is_empty()))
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
            let _ = writeln!(io::stderr().lock(), "Manifest Diff: {e}");
            ExitCode::from(2)
        }
    }
}
