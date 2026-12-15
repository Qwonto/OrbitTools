//! Small strict delimited-text reader. Keeps at most one decoded record.
//! Input has already been checked for UTF-8 and bounded by the CLI.
use std::borrow::Cow;

pub const MAX_ROWS: usize = 500_000;
pub const MAX_FIELDS: usize = 2_048;
const MAX_FIELD_BYTES: usize = 1024 * 1024;
const SEPARATORS: [u8; 4] = [b',', b';', b'\t', b'|'];

pub fn name(delimiter: u8) -> &'static str {
    match delimiter {
        b',' => "comma",
        b';' => "semicolon",
        b'\t' => "tab",
        b'|' => "pipe",
        _ => unreachable!(),
    }
}

pub fn parse_delimiter(s: &str) -> Result<u8, String> {
    SEPARATORS
        .into_iter()
        .find(|&v| name(v) == s)
        .ok_or_else(|| "--delimiter: comma, semicolon, tab или pipe".to_string())
}

pub fn detect(s: &str) -> Result<u8, String> {
    // Even an escaped double quote toggles twice, so it leaves the state intact.
    let mut quoted = false;
    let mut found = None;
    for b in s.bytes() {
        if b == b'"' {
            quoted = !quoted;
        } else if !quoted {
            if matches!(b, b'\r' | b'\n') {
                break;
            }
            if SEPARATORS.contains(&b) {
                if found.is_some_and(|x| x != b) {
                    return Err("Неоднозначный заголовок. Задайте --delimiter явно.".into());
                }
                found = Some(b);
            }
        }
    }
    // A one-column file has no evidence. Expect comma on subsequent rows.
    Ok(found.unwrap_or(b','))
}

pub struct Row<'a> {
    pub line: usize,
    pub cells: Vec<Cow<'a, str>>,
}

pub struct Reader<'a> {
    text: &'a str,
    delim: u8,
    pos: usize,
    line: usize,
}

impl<'a> Reader<'a> {
    pub fn new(text: &'a str, delim: u8) -> Self {
        Self {
            text,
            delim,
            pos: 0,
            line: 1,
        }
    }

    fn newline(&mut self) {
        let bytes = self.text.as_bytes();
        if bytes[self.pos] == b'\r' && bytes.get(self.pos + 1) == Some(&b'\n') {
            self.pos += 1;
        }
        self.pos += 1;
        self.line += 1;
    }

    fn field(&mut self) -> Result<Cow<'a, str>, String> {
        let bytes = self.text.as_bytes();
        let start = self.pos;
        let mut escaped = false;
        let cell = if bytes.get(start) == Some(&b'"') {
            self.pos += 1;
            loop {
                match bytes.get(self.pos) {
                    None => return Err(format!("Строка {}: незакрытая кавычка.", self.line)),
                    Some(b'"') if bytes.get(self.pos + 1) == Some(&b'"') => {
                        escaped = true;
                        self.pos += 2;
                    }
                    Some(b'"') => {
                        let part = &self.text[start + 1..self.pos];
                        self.pos += 1;
                        if let Some(&next) = bytes.get(self.pos) {
                            if next != self.delim && !matches!(next, b'\r' | b'\n') {
                                return Err(format!(
                                    "Строка {}: символы после закрывающей кавычки.",
                                    self.line
                                ));
                            }
                        }
                        break part;
                    }
                    Some(b'\r' | b'\n') => self.newline(),
                    Some(_) => self.pos += 1,
                }
            }
        } else {
            while let Some(&b) = bytes.get(self.pos) {
                if matches!(b, b'\r' | b'\n') || b == self.delim {
                    break;
                }
                if b == b'"' {
                    return Err(format!(
                        "Строка {}: кавычка внутри неэкранированного поля.",
                        self.line
                    ));
                }
                self.pos += 1;
            }
            &self.text[start..self.pos]
        };
        if cell.len() > MAX_FIELD_BYTES {
            return Err(format!("Строка {}: поле больше 1 МиБ.", self.line));
        }
        Ok(if escaped {
            Cow::Owned(cell.replace("\"\"", "\""))
        } else {
            Cow::Borrowed(cell)
        })
    }

    pub fn read(&mut self) -> Result<Option<Row<'a>>, String> {
        let bytes = self.text.as_bytes();
        if self.pos >= bytes.len() {
            return Ok(None);
        }
        let line = self.line;
        let mut cells = Vec::new();
        loop {
            if cells.len() >= MAX_FIELDS {
                return Err(format!("Строка {line}: больше {MAX_FIELDS} полей."));
            }
            cells.push(self.field()?);
            match bytes.get(self.pos) {
                None => break,
                Some(b'\r' | b'\n') => {
                    self.newline();
                    break;
                }
                Some(&b) if b == self.delim => self.pos += 1,
                _ => return Err(format!("Строка {line}: некорректный разделитель.")),
            }
        }
        Ok(Some(Row { line, cells }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn embedded_commas_quotes_newlines_and_physical_lines() {
        let s = "id,\"With;Comma\"\r\n1,\"Кот,\n\"\"Cat\"\"\"\r2,,";
        assert_eq!(detect(s).unwrap(), b',');
        let mut r = Reader::new(s, b',');
        assert_eq!(r.read().unwrap().unwrap().cells, ["id", "With;Comma"]);
        let row = r.read().unwrap().unwrap();
        assert_eq!(row.line, 2);
        assert_eq!(row.cells, ["1", "Кот,\n\"Cat\""]);
        let row = r.read().unwrap().unwrap();
        assert_eq!(row.line, 4);
        assert_eq!(row.cells, ["2", "", ""]);
        assert!(r.read().unwrap().is_none());
    }
    #[test]
    fn mixed_delimiters_not_guessed() {
        assert!(detect("a,b;c").is_err());
        assert_eq!(detect("\"a|b\"\tc").unwrap(), b'\t');
    }
    #[test]
    fn rejects_bad_quotes() {
        for s in ["\"bad\"x", "bad\"", "\"bad", "\"a\"\""] {
            assert!(Reader::new(s, b',').read().is_err(), "{s}");
        }
    }
    #[test]
    fn width_and_field_limits() {
        assert!(Reader::new(&",".repeat(MAX_FIELDS), b',').read().is_err());
        assert!(Reader::new(&"a".repeat(MAX_FIELD_BYTES + 1), b',')
            .read()
            .is_err());
    }
    #[test]
    fn does_not_skip_blank_records() {
        let mut r = Reader::new("one\n\n", b',');
        assert_eq!(r.read().unwrap().unwrap().cells, ["one"]);
        assert_eq!(r.read().unwrap().unwrap().cells, [""]);
        assert!(r.read().unwrap().is_none());
    }
}
