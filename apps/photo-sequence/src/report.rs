use crate::sequence::{Finding, Report};
use std::fmt::Write as _;
use std::io::{self, Write};

fn quote(value: &str) -> String {
    let mut s = String::new();
    s.push('"');
    for c in value.chars() {
        match c {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            c if c.is_control()
                || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}') =>
            {
                let _ = write!(s, "\\u{:04x}", c as u32);
            }
            c => s.push(c),
        }
    }
    s.push('"');
    s
}

fn describe(f: Finding, width: usize) -> String {
    match f {
        Finding::Gap(a, b) if a == b => format!("Нет номера {a:0width$}"),
        Finding::Gap(a, b) => format!("Нет номеров {a:0width$}…{b:0width$} ({})", b - a + 1),
        Finding::NeedJpeg(n) => format!("Для {n:0width$} нет JPEG"),
        Finding::NeedRaw(n) => format!("Для {n:0width$} нет RAW"),
        Finding::SeveralRaw(n, c) => format!("{n:0width$}: файлов RAW — {c}"),
        Finding::SeveralJpegs(n, c) => format!("{n:0width$}: файлов JPEG — {c}"),
        Finding::Outside(n) => format!("{n:0width$} вне заданного диапазона"),
    }
}

fn object(f: Finding) -> String {
    let (kind, first, last, count) = match f {
        Finding::Gap(a, b) => ("gap", a, b, b - a + 1),
        Finding::NeedJpeg(n) => ("missing_jpeg", n, n, 1),
        Finding::NeedRaw(n) => ("missing_raw", n, n, 1),
        Finding::SeveralRaw(n, c) => ("multiple_raw", n, n, c as u64),
        Finding::SeveralJpegs(n, c) => ("multiple_jpeg", n, n, c as u64),
        Finding::Outside(n) => ("outside_range", n, n, 1),
    };
    format!(r#"{{"kind":"{kind}","first":{first},"last":{last},"count":{count}}}"#)
}

pub fn write_json(out: &mut impl Write, r: &Report) -> io::Result<()> {
    write!(
        out,
        r#"{{"ok":{},"listed":{},"images":{},"ignored":{},"unnumbered":{},"skipped":{},"pairs":{},"groups":["#,
        r.clean(),
        r.listed,
        r.images,
        r.ignored,
        r.unnumbered,
        r.skipped,
        r.pairs
    )?;
    for (i, g) in r.groups.iter().enumerate() {
        if i != 0 {
            out.write_all(b",")?;
        }
        write!(
            out,
            r#"{{"prefix":{},"digits":{},"first":{},"last":{},"distinct":{},"missing":{},"unpaired":{},"collisions":{},"outside":{},"findings":["#,
            quote(&g.series.prefix),
            g.series.digits,
            g.range.first,
            g.range.last,
            g.distinct,
            g.results.missing,
            g.results.unpaired,
            g.results.collisions,
            g.results.outside
        )?;
        for (i, f) in g.results.findings.iter().enumerate() {
            if i != 0 {
                out.write_all(b",")?;
            }
            out.write_all(object(*f).as_bytes())?;
        }
        out.write_all(b"]}")?;
    }
    out.write_all(b"]}\n")
}

pub fn write_text(out: &mut impl Write, r: &Report) -> io::Result<()> {
    writeln!(
        out,
        "Photo Sequence  /  фото: {} · серий: {} · режим: {}",
        r.images,
        r.groups.len(),
        if r.pairs {
            "RAW + JPEG"
        } else {
            "нумерация"
        }
    )?;
    let mut shown = 0;
    let mut hidden = 0;
    for (index, g) in r.groups.iter().enumerate() {
        if index >= 24 {
            hidden += g.results.findings.len();
            continue;
        }
        let width = g.series.digits;
        writeln!(
            out,
            "  {}  {:0width$}…{:0width$} · разных номеров: {}",
            quote(&g.series.prefix),
            g.range.first,
            g.range.last,
            g.distinct
        )?;
        for f in &g.results.findings {
            if shown >= 40 {
                hidden += 1;
                continue;
            }
            writeln!(out, "    {}", describe(*f, width))?;
            shown += 1;
        }
    }
    if r.groups.len() > 24 || hidden > 0 {
        writeln!(
            out,
            "  Показано серий: {} из {}. Ещё замечаний: {hidden}. Полный отчёт: --json.",
            r.groups.len().min(24),
            r.groups.len()
        )?;
    }
    if r.ignored + r.unnumbered + r.skipped > 0 {
        writeln!(
            out,
            "Прочие элементы: {} · без номера: {} · пропущено: {}",
            r.ignored, r.unnumbered, r.skipped
        )?;
    }
    if r.clean() {
        writeln!(out, "OK: по именам отклонений не найдено.")
    } else {
        writeln!(
            out,
            "Проверьте исходную карту: разрыв нумерации не доказывает потерю снимка."
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn terminal_escape_and_json_encoding() {
        assert_eq!(quote("test\"\u{1b}"), r#""test\"\u001b""#);
        assert!(object(Finding::Gap(3, 10)).contains("\"count\":8"));
    }
}
