//! Compare *strings* from an inventory. No path in this module is opened.
use std::collections::{BTreeMap, BTreeSet};

const MAX_PATH: usize = 4096;
const MAX_ENTRIES: usize = 200_000;
pub enum Verdict<'a> {
    Present,
    External,
    Missing(String),
    Case(String, &'a str),
    Ambiguous(String),
    Unsafe(&'static str),
}

pub struct Inventory<'a> {
    names: BTreeMap<String, BTreeSet<&'a str>>,
    base: Vec<&'a str>,
}

fn invalid(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{2028}' | '\u{2029}' | '\u{200e}' | '\u{200f}')
}
fn component(s: &str) -> bool {
    if s.is_empty()
        || s.ends_with(['.', ' '])
        || s.chars().any(|c| invalid(c) || "<>:\"|?*/\\".contains(c))
    {
        return false;
    }
    let base = s
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    if matches!(
        base.as_str(),
        "CON" | "NUL" | "AUX" | "PRN" | "CONIN$" | "CONOUT$"
    ) {
        return false;
    }
    if let Some(n) = base
        .strip_prefix("COM")
        .or_else(|| base.strip_prefix("LPT"))
    {
        if matches!(
            n,
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
        ) {
            return false;
        }
    }
    true
}

fn valid_inventory_path(s: &str) -> bool {
    s.len() <= MAX_PATH && s.split('/').all(component)
}

fn percent_decode(text: &str) -> Result<String, &'static str> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(c) = bytes.next() {
        if c != b'%' {
            out.push(c);
            continue;
        }
        let mut next = || {
            bytes
                .next()
                .and_then(|b| (b as char).to_digit(16))
                .ok_or("invalid % escape")
        };
        let value = (next()? * 16 + next()?) as u8;
        if matches!(value, b'/' | b'\\') {
            return Err("encoded path separator");
        }
        out.push(value);
    }
    String::from_utf8(out).map_err(|_| "non-UTF-8 escape")
}

impl<'a> Inventory<'a> {
    pub fn new(list: &'a str, base: &'a str) -> Result<Self, String> {
        let base = base.strip_prefix("./").unwrap_or(base);
        if base.starts_with('/') {
            return Err("Base must be relative to the inventory root.".into());
        }
        let base = base.strip_suffix('/').unwrap_or(base);
        let base = match base {
            "" | "." => Vec::new(),
            s if valid_inventory_path(s) => s.split('/').collect(),
            _ => return Err("Use a repository-relative --base, e.g. docs/manual.".into()),
        };
        let mut names = BTreeMap::<String, BTreeSet<&'a str>>::new();
        // git ls-files -z contains unquoted raw names. Newline mode also accepts CRLF.
        let nul = list.contains('\0');
        let split = if nul { '\0' } else { '\n' };
        for (i, line) in list.split_terminator(split).enumerate() {
            if i >= MAX_ENTRIES {
                return Err("Inventory exceeds 200000 records.".into());
            }
            let line = if nul {
                line
            } else {
                line.strip_suffix('\r').unwrap_or(line)
            };
            if line.is_empty() && !nul {
                continue;
            }
            let name = line.strip_prefix("./").unwrap_or(line);
            if !valid_inventory_path(name) {
                return Err(format!("Inventory record {} is not a portable relative path; use UTF-8 and forward slashes.",i+1));
            }
            names.entry(name.to_lowercase()).or_default().insert(name);
        }
        Ok(Self { names, base })
    }
    pub fn check(&self, target: &str) -> Verdict<'_> {
        if target.chars().any(invalid) || target.contains('\\') {
            return Verdict::Unsafe("control character or backslash");
        }
        if ["https://", "http://"].iter().any(|p| {
            target
                .get(..p.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(p))
        }) {
            return Verdict::External;
        }
        let path = target.split(['#', '?']).next().unwrap_or("");
        if path.is_empty() || path.len() > MAX_PATH || path.starts_with('/') || path.ends_with('/')
        {
            return Verdict::Unsafe("empty, absolute, directory or oversized path");
        }
        let decoded = match percent_decode(path) {
            Ok(p) => p,
            Err(e) => return Verdict::Unsafe(e),
        };
        if decoded.ends_with("/.") || decoded.ends_with("/..") || decoded == "." || decoded == ".."
        {
            return Verdict::Unsafe("directory, not an image path");
        }
        let mut parts = self.base.clone();
        for piece in decoded.split('/') {
            match piece {
                "." => {}
                ".." => {
                    if parts.pop().is_none() {
                        return Verdict::Unsafe("path escapes the inventory root");
                    }
                }
                s if component(s) => parts.push(s),
                _ => return Verdict::Unsafe("non-portable path segment or unsupported URL scheme"),
            }
        }
        let normalized = parts.join("/");
        if normalized.is_empty() || normalized.len() > MAX_PATH {
            return Verdict::Unsafe("empty or oversized normalized path");
        }
        match self.names.get(&normalized.to_lowercase()) {
            None => Verdict::Missing(normalized),
            Some(names) if names.len() > 1 => Verdict::Ambiguous(normalized),
            Some(names) if names.contains(normalized.as_str()) => Verdict::Present,
            Some(names) => Verdict::Case(normalized, names.first().copied().unwrap_or("")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_case_conflict_and_missing() {
        let i = Inventory::new(
            "./img/Cat.svg\r\nimg/ДОМ.png\r\nimg/a.jpg\nimg/A.jpg\n",
            ".",
        )
        .unwrap();
        assert!(matches!(i.check("img/Cat.svg"), Verdict::Present));
        assert!(matches!(
            i.check("img/cat.svg"),
            Verdict::Case(_, "img/Cat.svg")
        ));
        assert!(matches!(
            i.check("img/дом.png"),
            Verdict::Case(_, "img/ДОМ.png")
        ));
        assert!(matches!(i.check("img/A.jpg"), Verdict::Ambiguous(_)));
        assert!(matches!(i.check("img/missing.jpg"), Verdict::Missing(_)));
    }
    #[test]
    fn git_inventory_and_encoded_urls() {
        let i = Inventory::new("one/a b.jpg\0one/a#b.jpg\0one/猫.png\0", "one/docs").unwrap();
        for path in [
            "../a%20b.jpg?raw=true#xx",
            "../a%23b.jpg",
            "../%E7%8C%AB.png",
        ] {
            assert!(matches!(i.check(path), Verdict::Present), "{path}");
        }
        assert!(matches!(
            i.check("HTTPS://example.org/i.png"),
            Verdict::External
        ));
    }
    #[test]
    fn no_external_targets_or_escapes() {
        let i = Inventory::new("", ".").unwrap();
        for bad in [
            "../x",
            "%2e%2e/x",
            "C:/temp/file",
            "file:///tmp/x",
            "foo//bar",
            "\\server\\x",
            "/img",
            "//host/img",
            "#only",
            "img/%0A.jpg",
            "a%2fb",
            "a%5Cb",
            "a%3Ab",
            "NUL.png",
            "CON.txt",
            "lpt9.tar.gz",
            "COM¹.png",
            "NUL .png",
            "x/..",
            "a/.",
            "a/%2e",
            "a/%2E%2E",
            "x/%ff",
            "x/%",
            "javascript:hi",
            "data:text/plain,abc",
            "a/\u{202e}txt.png",
        ] {
            assert!(matches!(i.check(bad), Verdict::Unsafe(_)), "{bad}");
        }
    }
    #[test]
    fn reject_bad_inventory() {
        for list in ["../a", "C:/Windows/a", "ok\0bad\nname\0", "a\\b", "foo/."] {
            assert!(Inventory::new(list, ".").is_err());
        }
        assert!(Inventory::new("a", "../b").is_err());
        assert!(Inventory::new("a", "/").is_err());
    }
}
