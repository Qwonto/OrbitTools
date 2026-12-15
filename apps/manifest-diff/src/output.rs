use crate::diff::{Change, Diff};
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

pub fn json(out: &mut impl Write, d: &Diff<'_>) -> io::Result<()> {
    write!(
        out,
        r#"{{"equal":{},"unchanged":{},"changed":{},"removed":{},"added":{},"possible_moves":{},"ambiguous_groups":{},"entries":["#,
        d.entries.is_empty(),
        d.same,
        d.changed,
        d.removed,
        d.added,
        d.moves,
        d.ambiguous_groups
    )?;
    for (i, e) in d.entries.iter().enumerate() {
        if i != 0 {
            out.write_all(b",")?;
        }
        match e {
            Change::Changed(name) => write!(out, r#"{{"kind":"changed","path":{}}}"#, quote(name))?,
            Change::Removed(name, ambiguous) => write!(
                out,
                r#"{{"kind":"removed","path":{},"ambiguous":{}}}"#,
                quote(name),
                ambiguous
            )?,
            Change::Added(name, ambiguous) => write!(
                out,
                r#"{{"kind":"added","path":{},"ambiguous":{}}}"#,
                quote(name),
                ambiguous
            )?,
            Change::PossibleMove(old, new) => write!(
                out,
                r#"{{"kind":"possible_move","from":{},"to":{}}}"#,
                quote(old),
                quote(new)
            )?,
        }
    }
    out.write_all(b"]}\n")
}

fn annotation(ambiguous: bool) -> &'static str {
    if ambiguous {
        "  [неоднозначное совпадение]"
    } else {
        ""
    }
}

pub fn text(out: &mut impl Write, d: &Diff<'_>) -> io::Result<()> {
    writeln!(out, "Manifest Diff  /  SHA-256 · без изменений: {}", d.same)?;
    if d.entries.is_empty() {
        return writeln!(out, "OK: списки совпадают по путям и хешам.");
    }
    writeln!(
        out,
        "Изменено: {} · удалено: {} · добавлено: {} · возможных переносов: {}",
        d.changed, d.removed, d.added, d.moves
    )?;
    for e in d.entries.iter().take(40) {
        match e {
            Change::Changed(name) => writeln!(out, "  ~  {}", quote(name))?,
            Change::Removed(name, ambiguous) => {
                writeln!(out, "  -  {}{}", quote(name), annotation(*ambiguous))?
            }
            Change::Added(name, ambiguous) => {
                writeln!(out, "  +  {}{}", quote(name), annotation(*ambiguous))?
            }
            Change::PossibleMove(old, new) => {
                writeln!(out, "  ?  {} → {}", quote(old), quote(new))?
            }
        }
    }
    if d.entries.len() > 40 {
        writeln!(
            out,
            "Ещё изменений: {}. Полный список: --json.",
            d.entries.len() - 40
        )?;
    }
    if d.ambiguous_groups > 0 {
        writeln!(
            out,
            "Неоднозначных групп: {}. Совпадающие копии не объединены.",
            d.ambiguous_groups
        )?;
    }
    if d.moves > 0 {
        writeln!(
            out,
            "?  Совпадение хешей само по себе не доказывает перенос."
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dangerous_controls_escaped_for_terminal_and_json() {
        assert_eq!(
            quote("a\nb\u{1b}\"\u{202e}\\x"),
            r#""a\u000ab\u001b\"\u202e\\x""#
        );
    }
}
