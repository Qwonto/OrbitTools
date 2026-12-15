use crate::csv::{self, Reader};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;

const DETAIL_LIMIT: usize = 20;
const HEADER_BYTES: usize = 256;

#[derive(Default)]
pub struct Rules {
    pub delimiter: Option<u8>,
    pub required: Vec<String>,
    pub key: Option<String>,
    pub any_order: bool,
}

struct Finding {
    code: &'static str,
    line: usize,
    detail: String,
}

pub struct Report {
    rows: usize,
    width: usize,
    delimiter: u8,
    counts: BTreeMap<&'static str, usize>,
    details: Vec<Finding>,
}

fn quoted(s: &str) -> String {
    let mut out = String::new();
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control()
                || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}') =>
            {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

impl Report {
    fn add(&mut self, code: &'static str, line: usize, detail: impl FnOnce() -> String) {
        *self.counts.entry(code).or_default() += 1;
        if self.details.len() < DETAIL_LIMIT {
            self.details.push(Finding {
                code,
                line,
                detail: detail(),
            });
        }
    }
    pub fn clean(&self) -> bool {
        self.counts.is_empty()
    }

    pub fn display(&self, json: bool) -> String {
        let total: usize = self.counts.values().sum();
        let omitted = total - self.details.len();
        if json {
            let counts = self
                .counts
                .iter()
                .map(|(k, v)| format!("\"{k}\":{v}"))
                .collect::<Vec<_>>()
                .join(",");
            let details = self
                .details
                .iter()
                .map(|d| {
                    format!(
                        r#"{{"code":"{}","line":{},"detail":{}}}"#,
                        d.code,
                        d.line,
                        quoted(&d.detail)
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            return format!(
                r#"{{"ok":{},"rows":{},"columns":{},"delimiter":"{}","findings":{},"counts":{{{}}},"details":[{}],"omitted":{}}}"#,
                self.clean(),
                self.rows,
                self.width,
                csv::name(self.delimiter),
                total,
                counts,
                details,
                omitted
            );
        }
        let mut out = format!(
            "CSV Contract  /  колонок: {} · записей: {} · {}\n",
            self.width,
            self.rows,
            csv::name(self.delimiter)
        );
        if self.clean() {
            out.push_str("OK: по заданным правилам отклонений нет.");
            return out;
        }
        for f in &self.details {
            let _ = writeln!(out, "  L{:<5} {:<16} {}", f.line, f.code, f.detail);
        }
        if omitted != 0 {
            let _ = writeln!(out, "  …ещё {omitted} замечаний.");
        }
        let _ = write!(out, "Замечаний: {total}.");
        out
    }
}

fn read_headers(r: &mut Reader<'_>) -> Result<Vec<String>, String> {
    let row = r.read()?.ok_or("Нет заголовка.")?;
    let mut names = Vec::new();
    let mut seen = HashSet::new();
    for (i, name) in row.cells.into_iter().enumerate() {
        if name.trim().is_empty() {
            return Err(format!("Нет имени у колонки {}.", i + 1));
        }
        if name.len() > HEADER_BYTES {
            return Err(format!(
                "Имя колонки {} длиннее {HEADER_BYTES} байт.",
                i + 1
            ));
        }
        if !seen.insert(name.clone()) {
            return Err(format!(
                "Повтор имени колонки {}. Сопоставление неоднозначно.",
                i + 1
            ));
        }
        names.push(name.into_owned());
    }
    Ok(names)
}

fn separator(text: &str, rule: Option<u8>) -> Result<u8, String> {
    rule.map_or_else(|| csv::detect(text), Ok)
}

pub fn audit(input: &str, reference: Option<&str>, rules: Rules) -> Result<Report, String> {
    let delimiter = separator(input, rules.delimiter)?;
    let mut current = Reader::new(input, delimiter);
    let headers = read_headers(&mut current)?;
    let indexes: HashMap<&str, usize> = headers
        .iter()
        .enumerate()
        .map(|(i, h)| (h.as_str(), i))
        .collect();
    let mut report = Report {
        rows: 0,
        width: headers.len(),
        delimiter,
        counts: BTreeMap::new(),
        details: Vec::new(),
    };

    let expected = if let Some(text) = reference {
        let sep = separator(text, rules.delimiter).map_err(|e| format!("Эталон: {e}"))?;
        let names =
            read_headers(&mut Reader::new(text, sep)).map_err(|e| format!("Эталон: {e}"))?;
        if sep != delimiter && names.len() > 1 && headers.len() > 1 {
            report.add("delimiter", 1, || {
                format!(
                    "Нужен {}, получен {}.",
                    csv::name(sep),
                    csv::name(delimiter)
                )
            });
        }
        let names_set: HashSet<_> = names.iter().map(String::as_str).collect();
        for name in &names {
            if !indexes.contains_key(name.as_str()) {
                report.add("missing_column", 1, || {
                    format!("Нет колонки {}.", quoted(name))
                });
            }
        }
        for name in &headers {
            if !names_set.contains(name.as_str()) {
                report.add("extra_column", 1, || {
                    format!("Лишняя колонка {}.", quoted(name))
                });
            }
        }
        if !rules.any_order
            && names_set.len() == indexes.len()
            && headers.iter().all(|h| names_set.contains(h.as_str()))
        {
            for (i, h) in headers.iter().enumerate() {
                if names[i] != *h {
                    report.add("column_order", 1, || {
                        format!(
                            "Колонка {}: нужна {}, получена {}.",
                            i + 1,
                            quoted(&names[i]),
                            quoted(h)
                        )
                    });
                }
            }
        }
        Some(names)
    } else {
        None
    };

    let mut required = BTreeMap::new();
    for field in rules.required.iter().chain(rules.key.iter()) {
        if let Some(names) = &expected {
            if !names.contains(field) {
                return Err(format!(
                    "В эталоне нет требуемой колонки {}.",
                    quoted(field)
                ));
            }
        }
        if let Some(&i) = indexes.get(field.as_str()) {
            required.insert(i, field);
        } else if expected.is_none() {
            return Err(format!(
                "Заданной колонки {} нет в заголовке.",
                quoted(field)
            ));
        }
    }
    let key_id = rules.key.as_deref().and_then(|k| indexes.get(k)).copied();
    let mut seen = HashMap::new();
    while let Some(row) = current.read()? {
        report.rows += 1;
        if report.rows > csv::MAX_ROWS {
            return Err(format!("Больше {} записей.", csv::MAX_ROWS));
        }
        if row.cells.len() != headers.len() {
            report.add("row_width", row.line, || {
                format!(
                    "Ожидалось полей: {}, получено: {}. Значения не проверялись.",
                    headers.len(),
                    row.cells.len()
                )
            });
            continue;
        }
        for (&idx, label) in &required {
            if row.cells[idx].trim().is_empty() {
                report.add("blank", row.line, || {
                    format!("Пустое поле {}.", quoted(label))
                });
            }
        }
        if let Some(idx) = key_id {
            let key = &row.cells[idx];
            if !key.trim().is_empty() {
                if let Some(first) = seen.get(key.as_ref()) {
                    report.add("duplicate_key", row.line, || {
                        format!("Ключ уже встречался в строке {first}.")
                    });
                } else {
                    seen.insert(key.clone(), row.line);
                }
            }
        }
    }
    if report.rows == 0 {
        report.add("no_records", 1, || {
            "Только заголовок, без записей.".to_string()
        });
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contract_drift_not_counted_as_many_moves() {
        let r = audit("c;d;a\n1;2;3", Some("a,b,c"), Rules::default()).unwrap();
        assert_eq!(
            r.counts,
            BTreeMap::from([("missing_column", 1), ("extra_column", 1), ("delimiter", 1)])
        );
    }
    #[test]
    fn switches_order_and_finds_required_by_name() {
        let rules = Rules {
            required: vec!["a".into()],
            any_order: true,
            ..Default::default()
        };
        let r = audit("b,a\nx,\n", Some("a,b"), rules).unwrap();
        assert_eq!(r.counts, BTreeMap::from([("blank", 1)]));
        let r = audit("b,a\nx,y\n", Some("a,b\nignored"), Rules::default()).unwrap();
        assert_eq!(r.counts["column_order"], 2);
    }
    #[test]
    fn rejects_ambiguous_headers() {
        for s in ["", "a, ", "a,a", "a,\"a\""] {
            assert!(audit(s, None, Rules::default()).is_err());
        }
    }
    #[test]
    fn keeps_only_twenty_samples_and_redacts_values() {
        let input = "i\n".to_string() + &"secret-record\n".repeat(80);
        let r = audit(
            &input,
            None,
            Rules {
                key: Some("i".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(r.details.len(), DETAIL_LIMIT);
        assert!(r.display(true).contains("\"omitted\":59"));
        assert!(!r.display(false).contains("secret-record"));
        assert_eq!(r.counts["duplicate_key"], 79);
    }
    #[test]
    fn bad_width_and_quoted_newline_lines() {
        let r = audit(
            "i,n\r\nA,\"s\r\nt\"\r\nB\r\nA,ok",
            None,
            Rules {
                key: Some("i".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(r.rows, 3);
        assert_eq!(r.details[0].line, 4);
        assert_eq!(r.details[1].line, 5);
    }
    #[test]
    fn text_identity_not_numeric() {
        let r = audit(
            "i\n1\n01\n 1\n",
            None,
            Rules {
                key: Some("i".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(r.clean());
    }
    #[test]
    fn strict_header_only_new_input() {
        let r = audit("i\n", None, Rules::default()).unwrap();
        assert_eq!(r.counts["no_records"], 1);
    }
}
