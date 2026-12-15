//! An intentionally small delimiter grammar and a plain-text GFM renderer.
//! No spreadsheet, link, template, or command is evaluated by this program.

pub const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_CELL_BYTES: usize = 64 * 1024;
const MAX_ROWS: usize = 5000;
const MAX_COLUMNS: usize = 80;
const MAX_CELLS: usize = 100_000;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Alignment {
    Auto,
    Left,
    Center,
    Right,
}

impl Alignment {
    pub fn from_spec(spec: &str) -> Result<Vec<Self>, String> {
        if spec.len() > MAX_COLUMNS * 7 {
            return Err("--align: too many entries".into());
        }
        let mut result = Vec::new();
        for part in spec.split(',') {
            let item = match part {
                "auto" | "a" => Self::Auto,
                "left" | "l" => Self::Left,
                "center" | "c" => Self::Center,
                "right" | "r" => Self::Right,
                _ => {
                    return Err(
                        "--align: expected auto, left, center, right or a comma-separated list"
                            .into(),
                    )
                }
            };
            result.push(item);
        }
        Ok(result)
    }
}

pub struct Options {
    pub delimiter: char,
    pub literal: bool,
    pub no_header: bool,
    pub russian: bool,
    pub alignment: Vec<Alignment>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            delimiter: '\t',
            literal: false,
            no_header: false,
            russian: false,
            alignment: vec![Alignment::Auto],
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Start,
    Bare,
    Quoted,
    Closed,
}

type Row = Vec<String>;

#[derive(Default)]
struct Table {
    rows: Vec<Row>,
    current: Row,
    cell: String,
    total: usize,
}

impl Table {
    fn finish_cell(&mut self, line: usize) -> Result<(), String> {
        if self.current.len() >= MAX_COLUMNS {
            return Err(format!("line {line}: more than {MAX_COLUMNS} columns"));
        }
        if self.total >= MAX_CELLS {
            return Err(format!("more than {MAX_CELLS} cells"));
        }
        self.current.push(std::mem::take(&mut self.cell));
        self.total += 1;
        Ok(())
    }

    fn finish_row(&mut self, line: usize) -> Result<(), String> {
        self.finish_cell(line)?;
        if self.rows.len() >= MAX_ROWS {
            return Err(format!("more than {MAX_ROWS} rows"));
        }
        if let Some(first) = self.rows.first() {
            if self.current.len() != first.len() {
                return Err(format!(
                    "line {line}: expected {} columns, got {}",
                    first.len(),
                    self.current.len()
                ));
            }
        }
        self.rows.push(std::mem::take(&mut self.current));
        Ok(())
    }
}

fn parse(source: &str, options: &Options) -> Result<Vec<Row>, String> {
    if source.len() > MAX_BYTES {
        return Err("input exceeds 2 MiB".into());
    }
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    if source.trim().is_empty() {
        return Err("empty input".into());
    }
    let normalized = source.replace("\r\n", "\n").replace('\r', "\n");
    let mut table = Table::default();
    let mut state = State::Start;
    let mut line = 1;
    for ch in normalized.chars() {
        if (ch.is_control() && !matches!(ch, '\t' | '\n'))
            || matches!(ch,'\u{061c}'|'\u{200e}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{feff}'|'\u{fffe}'|'\u{ffff}')
        {
            return Err(format!(
                "line {line}: control or direction override is not supported"
            ));
        }
        if state == State::Quoted {
            if ch == '"' {
                state = State::Closed;
            } else {
                table.cell.push(ch);
            }
        } else if ch == options.delimiter {
            table.finish_cell(line)?;
            state = State::Start;
        } else if ch == '\n' {
            table.finish_row(line)?;
            state = State::Start;
        } else if ch == '"' && !options.literal {
            match state {
                State::Start => state = State::Quoted,
                State::Closed => {
                    table.cell.push('"');
                    state = State::Quoted;
                }
                State::Bare => {
                    return Err(format!(
                        "line {line}: quote in unquoted field; use --literal for raw text"
                    ))
                }
                State::Quoted => unreachable!(),
            }
        } else if state == State::Closed {
            return Err(format!(
                "line {line}: expected delimiter or newline after closing quote"
            ));
        } else {
            table.cell.push(ch);
            state = State::Bare;
        }
        if table.cell.len() > MAX_CELL_BYTES {
            return Err(format!("line {line}: cell exceeds 64 KiB"));
        }
        if ch == '\n' {
            line += 1;
        }
    }
    if state == State::Quoted {
        return Err(format!("line {line}: unterminated quoted field"));
    }
    if !normalized.ends_with('\n') {
        table.finish_row(line)?;
    }
    Ok(table.rows)
}

// Deliberately narrow: leading-zero identifiers are not numbers. Decimals with
// a comma or a period and optional percentages are aligned without rounding.
fn numeric(text: &str) -> bool {
    let v = text.trim();
    let v = v.strip_prefix(['+', '-']).unwrap_or(v);
    let v = v.strip_suffix('%').unwrap_or(v);
    let (a, b) = match v.split_once(['.', ',']) {
        Some((_, "")) => return false,
        Some(pair) => pair,
        None => (v, ""),
    };
    !(a.is_empty() || a.len() > 1 && a.starts_with('0'))
        && a.bytes().chain(b.bytes()).all(|v| v.is_ascii_digit())
}

fn append_text(out: &mut String, value: &str) {
    // Explicitly display a leading apostrophe on formula-like cells. This is
    // a presentation guard, not a way to make arbitrary spreadsheet imports safe.
    let first = value.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{200b}');
    if first.starts_with(['=', '+', '-', '@']) && !numeric(first) {
        out.push_str("&#39;");
    }
    let keep_decimal = numeric(value);
    let mut prev_space = true;
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        let entity = match c {
            '&' => "&amp;",
            '<' => "&lt;",
            '>' => "&gt;",
            '|' => "&#124;",
            '\\' => "&#92;",
            '\u{60}' => "&#96;",
            '[' => "&#91;",
            ']' => "&#93;",
            '(' => "&#40;",
            ')' => "&#41;",
            '*' => "&#42;",
            '_' => "&#95;",
            '~' => "&#126;",
            '!' => "&#33;",
            '@' => "&#64;",
            '#' => "&#35;",
            ':' => "&#58;",
            '$' => "&#36;",
            '.' if !keep_decimal => "&#46;",
            '\n' => " ↵ ",
            '\t' => " ⇥ ",
            ' ' if prev_space || chars.peek().is_none() => "&#160;",
            _ => {
                out.push(c);
                prev_space = c == ' ';
                continue;
            }
        };
        out.push_str(entity);
        prev_space = c == ' ';
    }
}

fn row(out: &mut String, data: &[String]) {
    out.push('|');
    for field in data {
        out.push(' ');
        append_text(out, field);
        out.push_str(" |");
    }
    out.push('\n');
}

pub fn convert(source: &str, options: &Options) -> Result<String, String> {
    let rows = parse(source, options)?;
    let width = rows[0].len();
    if options.alignment.len() != 1 && options.alignment.len() != width {
        return Err(format!(
            "--align: expected 1 or {width} entries, got {}",
            options.alignment.len()
        ));
    }
    let mut out = String::new();
    let data = if options.no_header {
        let word = if options.russian {
            "Столбец"
        } else {
            "Column"
        };
        let header: Row = (1..=width).map(|i| format!("{word} {i}")).collect();
        row(&mut out, &header);
        &rows[..]
    } else {
        row(&mut out, &rows[0]);
        &rows[1..]
    };

    out.push('|');
    for index in 0..width {
        let mode = if options.alignment.len() == 1 {
            options.alignment[0]
        } else {
            options.alignment[index]
        };
        let divider = match mode {
            Alignment::Auto => {
                let mut nonempty = data
                    .iter()
                    .map(|r| r[index].trim())
                    .filter(|s| !s.is_empty())
                    .peekable();
                if nonempty.peek().is_some() && nonempty.all(numeric) {
                    "---:"
                } else {
                    "---"
                }
            }
            Alignment::Left => ":---",
            Alignment::Right => "---:",
            Alignment::Center => ":---:",
        };
        out.push(' ');
        out.push_str(divider);
        out.push_str(" |");
    }
    out.push('\n');
    for r in data {
        row(&mut out, r);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t(s: &str) -> Result<String, String> {
        convert(s, &Options::default())
    }

    #[test]
    fn decimal_comma_and_ids_are_not_rewritten() {
        assert_eq!(
            t("\u{feff}Код\tЦена\r\n001\t2,50\r\n014\t-3.10\r\n").unwrap(),
            "| Код | Цена |\n| --- | ---: |\n| 001 | 2,50 |\n| 014 | -3.10 |\n"
        );
        for v in ["-3", "+4.50", "0.1%", "1,5", "5%"] {
            assert!(numeric(v));
        }
        for v in ["", "+", "-1+2", "3.", "1,2.3", "00", "1e5", "1%2", "100%%"] {
            assert!(!numeric(v));
        }
    }

    #[test]
    fn quoted_newlines_and_separators_take_one_row() {
        let source = "A\tB\r\"one\t two\"\t\"x\"\"y\r\nz\"\r\nfoo\t";
        let result = t(source).unwrap();
        assert_eq!(result.lines().count(), 4);
        assert!(result.contains("one ⇥  two") && result.contains("x\"y ↵ z"));
        assert!(result.ends_with("| foo |  |\n"));
    }

    #[test]
    fn errors_not_silent_repair() {
        for bad in [
            "",
            "  \t\n",
            "\"unclosed",
            "\"ok\"oops",
            "a\"b\n",
            "a\tb\nc\n",
            "a\n\nb\tc",
            "a\0b",
            "a\u{202e}b",
        ] {
            assert!(t(bad).is_err(), "{bad:?}");
        }
        assert!(t("a\tb\n\"x\ny\"\tz\nx").unwrap_err().contains("line 4"));
        let literal = Options {
            literal: true,
            ..Options::default()
        };
        assert!(convert("a\"b", &literal).unwrap().contains("a\"b"));
    }

    #[test]
    fn markup_does_not_create_authored_tags_links_or_extra_columns() {
        let text="a\tb\n![x](https://bad.example/x)|\\\t<img src=x onerror=alert(1)>\nwww.example.org\tuser@example.org\n&colon;foo\t\u{60}a|b\u{60}";
        let markdown = t(text).unwrap();
        for active in [
            "<", ">", "&colon;", "![", "https:", "www.", "@", "\u{60}", "\\",
        ] {
            assert!(!markdown.contains(active), "{active}");
        }
        assert!(markdown.contains("&#124;"));
        assert!(markdown.lines().all(|l| l.matches('|').count() == 3));
    }

    #[test]
    fn formula_markers_are_visible_even_after_space() {
        let s = t("item\n=1+2\n  -cmd\n@evil\n+SUM(A1)\n-7,50\n +25%").unwrap();
        assert_eq!(s.matches("&#39;").count(), 4);
        assert!(s.contains("-7,50"));
    }

    #[test]
    fn bounded_aggregation() {
        for input in [
            "x".repeat(MAX_CELL_BYTES + 1),
            "x\n".repeat(MAX_ROWS + 1),
            "x\t".repeat(MAX_COLUMNS),
            ("x\t".repeat(49) + "x\n").repeat(2001),
            "a".repeat(MAX_BYTES + 1),
        ] {
            assert!(t(&input).is_err());
        }
    }

    #[test]
    fn explicit_header_and_per_column_alignment() {
        let o = Options {
            no_header: true,
            russian: true,
            delimiter: ';',
            alignment: Alignment::from_spec("l,c,r").unwrap(),
            ..Options::default()
        };
        let result = convert("один;два;три", &o).unwrap();
        assert_eq!(result,"| Столбец 1 | Столбец 2 | Столбец 3 |\n| :--- | :---: | ---: |\n| один | два | три |\n");
        assert!(convert("a;b", &o).is_err());
        assert!(Alignment::from_spec("a,x").is_err());
    }
}
