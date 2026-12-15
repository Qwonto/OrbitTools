//! Parse SHA-256 text manifests. File names never become filesystem paths.
use std::collections::btree_map::Entry;
use std::collections::BTreeMap;
use std::io::Read;

pub const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_ENTRIES: usize = 150_000;
const MAX_PATH: usize = 4096;
pub type Hash = [u8; 32];
pub struct Record {
    pub digest: Hash,
    line: usize,
}
pub type Manifest = BTreeMap<String, Record>;

fn nibble(x: u8) -> Option<u8> {
    match x {
        b'0'..=b'9' => Some(x - b'0'),
        b'a'..=b'f' => Some(x - b'a' + 10),
        b'A'..=b'F' => Some(x - b'A' + 10),
        _ => None,
    }
}

fn hash(s: &str) -> Option<Hash> {
    if s.len() != 64 {
        return None;
    }
    let mut result = [0; 32];
    for (i, pair) in s.as_bytes().chunks_exact(2).enumerate() {
        result[i] = nibble(pair[0])? * 16 + nibble(pair[1])?;
    }
    Some(result)
}

fn decode(name: &str) -> Result<String, &'static str> {
    let mut out = String::new();
    let mut chars = name.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('\\') => out.push('\\'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            _ => return Err("Неизвестная escape-последовательность GNU."),
        }
    }
    Ok(out)
}

fn parse_row(line: &str) -> Result<(String, Hash), &'static str> {
    // Limit the work in a single line, including GNU escape sequences.
    if line.len() > MAX_PATH * 2 + 128 {
        return Err("Слишком длинная строка.");
    }
    if line.contains(['\0', '\r']) {
        return Err("Недопустимый NUL или CR в записи.");
    }
    let invalid = "Нужна запись SHA-256 GNU или OpenSSL.";
    let invalid_hash = "Ожидается SHA-256 из 64 шестнадцатеричных цифр.";
    let (path, digest) = if let Some((rest, separator)) = [
        ("SHA256(", ")= "),
        ("SHA2-256(", ")= "),
        ("SHA256 (", ") = "),
        ("SHA2-256 (", ") = "),
    ]
    .into_iter()
    .find_map(|(pattern, sep)| line.strip_prefix(pattern).map(|s| (s, sep)))
    {
        let (name, hex) = rest.rsplit_once(separator).ok_or(invalid)?;
        (name.to_owned(), hash(hex).ok_or(invalid_hash)?)
    } else {
        // GNU text: digest + space + space + filename.
        // GNU binary: digest + space + '*' + filename.
        // If a filename needs escapes, GNU prefixes the entire line with '\'.
        let escaped = line.starts_with('\\');
        let raw = line.strip_prefix('\\').unwrap_or(line);
        let hex = raw.get(..64).ok_or(invalid_hash)?;
        let digest = hash(hex).ok_or(invalid_hash)?;
        let tail = &raw[64..];
        let name = tail
            .strip_prefix("  ")
            .or_else(|| tail.strip_prefix(" *"))
            .ok_or(invalid)?;
        let path = if escaped {
            decode(name)?
        } else {
            name.to_string()
        };
        (path, digest)
    };
    if path.is_empty() || path.len() > MAX_PATH {
        return Err("Имя должно занимать от 1 до 4096 байт.");
    }
    Ok((path, digest))
}

pub fn read(reader: impl Read) -> Result<Manifest, String> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_BYTES {
        return Err("Файл больше 16 МиБ.".into());
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| "Ожидается UTF-8.")?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = Manifest::new();
    for (i, s) in text.lines().enumerate() {
        let line = i + 1;
        if s.is_empty() {
            continue;
        }
        if rows.len() >= MAX_ENTRIES {
            return Err(format!("Больше {MAX_ENTRIES} записей."));
        }
        let (path, digest) = parse_row(s).map_err(|e| format!("Строка {line}: {e}"))?;
        match rows.entry(path) {
            Entry::Occupied(old) => {
                return Err(format!(
                    "Строки {} и {line}: повтор одного пути.",
                    old.get().line
                ))
            }
            Entry::Vacant(slot) => {
                slot.insert(Record { digest, line });
            }
        }
    }
    if rows.is_empty() {
        return Err("Нет записей. Пустой файл не считается снимком.".into());
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    const D: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    #[test]
    fn text_binary_and_literal_star() {
        assert_eq!(parse_row(&format!("{D} *a b")).unwrap().0, "a b");
        assert_eq!(parse_row(&format!("{D}  *a")).unwrap().0, "*a");
        assert_eq!(parse_row(&format!("{D}   a ")).unwrap().0, " a ");
        assert!(parse_row(&format!("{D} file")).is_err());
    }
    #[test]
    fn escapes_decoded_only_when_flagged() {
        assert_eq!(
            parse_row(&format!("\\{D}  one\\\\two\\n\\r")).unwrap().0,
            "one\\two\n\r"
        );
        assert_eq!(
            parse_row(&format!(r"{D}  C:\new.txt")).unwrap().0,
            r"C:\new.txt"
        );
        assert!(parse_row(&format!("\\{D}  \\q")).is_err());
        assert!(parse_row(&format!("\\{D}  path\\")).is_err());
    }
    #[test]
    fn openssl_and_bsd_names_can_contain_parentheses() {
        let name = "old) = sums (copy).zip";
        for text in [
            format!("SHA256({name})= {D}"),
            format!("SHA2-256({name})= {D}"),
            format!("SHA256 ({name}) = {D}"),
        ] {
            assert_eq!(parse_row(&text).unwrap().0, name);
        }
    }
    #[test]
    fn exact_names_and_canonical_hash() {
        let s = format!("\u{feff}{D}  foo\r\n{} *FOO\r\n", D.to_uppercase());
        let rows = read(s.as_bytes()).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows["foo"].digest, rows["FOO"].digest);
        assert_eq!(rows["foo"].digest[0], 0xba);
    }
    #[test]
    fn duplicate_paths_after_decoding_are_rejected() {
        let s = format!("{D}  a\\b\n\\{D} *a\\\\b\n");
        assert!(read(s.as_bytes()).err().unwrap().contains("1 и 2"));
    }
    #[test]
    fn bad_or_ambiguous_line_never_partially_compared() {
        for s in [
            "".into(),
            "\n".into(),
            format!("{D}  ok\ninvalid"),
            format!("{D}  "),
            format!("{D}  a\0b"),
            format!("{D}  {}", "x".repeat(MAX_PATH + 1)),
            format!("é{}  a", "x".repeat(62)),
            format!("{}я  x", "f".repeat(63)),
            format!("{}  x", "G".repeat(64)),
        ] {
            assert!(read(s.as_bytes()).is_err());
        }
    }
    #[test]
    fn caps_input() {
        assert!(read(std::io::repeat(b'y')).is_err());
        assert!(read(&b"\xff\xfe"[..]).is_err());
    }
}
