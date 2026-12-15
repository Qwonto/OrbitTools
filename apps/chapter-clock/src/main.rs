use std::fmt::Write as _;
use std::io::{self, BufRead, IsTerminal, Read, Write};

const MAX_INPUT: usize = 65_536;
const WEEK: u32 = 7 * 24 * 60 * 60;
const HELP: &str = r#"Chapter Clock · главы видеоролика

  chapter-clock "00:20 Intro" "03:15 Episode" "00:30 Credits"
  chapter-clock --stdin --total 05:40 < segments.txt
  chapter-clock --starts --total 05:40 --ffmetadata < starts.txt

Ввод: длительность ММ:СС или ЧЧ:ММ:СС, пробел, заголовок.
--starts    вместо длительностей указаны моменты начала (нужен --total)
--total     сверить общую длительность или указать конец последней главы
--ffmetadata экспорт глав в текстовый формат FFmpeg вместо списка меток
--stdin     строки из стандартного ввода, по одной главе на строку
Без аргументов: диалог в терминале или чтение из канала.

Минимум 3 главы, каждая от 10 секунд, до 7 суток суммарно.
Программа не читает видео, не подключается к аккаунтам и ничего не публикует.
"#;
type Result<T> = std::result::Result<T, String>;
fn seconds(s: &str) -> Result<u32> {
    let parts: Vec<_> = s.split(':').collect();
    let err = "нужно время ММ:СС или ЧЧ:ММ:СС";
    if !(2..=3).contains(&parts.len()) {
        return Err(err.into());
    }
    let mut total = 0u32;
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() || (i > 0 && p.len() != 2) || !p.bytes().all(|b| b.is_ascii_digit()) {
            return Err(err.into());
        }
        let n: u32 = p.parse().map_err(|_| err)?;
        if i > 0 && n >= 60 {
            return Err(err.into());
        }
        total = total
            .checked_mul(60)
            .and_then(|a| a.checked_add(n))
            .filter(|&t| t <= WEEK)
            .ok_or("время превышает семь суток")?;
    }
    Ok(total)
}
fn clock(s: u32) -> String {
    if s >= 3600 {
        format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}
#[derive(Debug)]
struct Chapter<'a> {
    line: usize,
    start: u32,
    end: u32,
    title: &'a str,
}
fn parse(input: &str, starts: bool, total: Option<u32>) -> Result<Vec<Chapter<'_>>> {
    if starts && total.is_none() {
        return Err("--starts требует общую длительность --total".into());
    }
    let mut chapters = Vec::<Chapter>::new();
    let mut cursor = 0;
    for (index, line) in input.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let n = index + 1;
        if chapters.len() >= 1000 {
            return Err("допустимо до 1000 глав".into());
        }
        let (mark, title) = line
            .split_once(char::is_whitespace)
            .ok_or_else(|| format!("строка {n}: ждём время и заголовок"))?;
        let title = title.trim();
        if title.is_empty() || title.chars().count() > 240 || title.chars().any(|c| {
            c.is_control()
                || matches!(c,'\u{2028}'|'\u{2029}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        }) {
            return Err(format!(
                "строка {n}: нужен заголовок до 240 символов без управляющих кодов"
            ));
        }
        let value = seconds(mark).map_err(|e| format!("строка {n}: {e}"))?;
        let (start, end) = if starts {
            if let Some(last) = chapters.last_mut() {
                if value <= last.start {
                    return Err(format!("строка {n}: метки должны строго возрастать"));
                }
                last.end = value;
            } else if value != 0 {
                return Err(format!(
                    "строка {n}: первая глава должна начинаться в 00:00"
                ));
            }
            (value, total.unwrap())
        } else {
            let beginning = cursor;
            cursor += value;
            if cursor > WEEK {
                return Err("общая длительность превышает семь суток".into());
            }
            (beginning, cursor)
        };
        chapters.push(Chapter {
            line: n,
            start,
            end,
            title,
        });
    }
    if chapters.len() < 3 {
        return Err("нужны минимум три главы".into());
    }
    if !starts && total.is_some_and(|t| t != cursor) {
        return Err(format!(
            "главы занимают {}, ожидалось {}",
            clock(cursor),
            clock(total.unwrap())
        ));
    }
    for c in &chapters {
        if c.end <= c.start {
            return Err(format!("строка {}: конец не позже начала главы", c.line));
        }
        if c.end - c.start < 10 {
            return Err(format!(
                "строка {}: глава длится {} с, нужно хотя бы 10 с",
                c.line,
                c.end - c.start
            ));
        }
    }
    Ok(chapters)
}
fn render(chapters: &[Chapter], metadata: bool) -> String {
    let mut out = String::new();
    if metadata {
        out.push_str(";FFMETADATA1\n");
    }
    for c in chapters {
        if metadata {
            write!(
                out,
                "[CHAPTER]\nTIMEBASE=1/1\nSTART={}\nEND={}\ntitle=",
                c.start, c.end
            )
            .unwrap();
            for ch in c.title.chars() {
                if matches!(ch, '=' | '#' | ';' | '\\') {
                    out.push('\\');
                }
                out.push(ch);
            }
            out.push('\n');
        } else {
            writeln!(out, "{} {}", clock(c.start), c.title).unwrap();
        }
    }
    out
}
fn read_lines(tty: bool) -> Result<String> {
    let mut input = io::stdin().lock().take((MAX_INPUT + 1) as u64);
    let mut buf = String::new();
    if tty {
        eprintln!("Chapter Clock · по одной главе на строку, например: 00:35 Вступление\nПустая строка завершает ввод.");
        loop {
            let n = buf.len();
            if input.read_line(&mut buf).map_err(|_| "нужен ввод UTF-8")? == 0
                || buf[n..].trim().is_empty()
            {
                break;
            }
        }
    } else {
        input
            .read_to_string(&mut buf)
            .map_err(|_| "нужен ввод UTF-8")?;
    }
    if buf.len() > MAX_INPUT {
        return Err("превышено ограничение ввода 64 КиБ".into());
    }
    Ok(buf)
}
fn run(tty: bool) -> Result<String> {
    let (mut starts, mut stdin, mut metadata, mut total) = (false, false, false, None);
    let mut rows = Vec::new();
    let mut used = 0usize;
    let mut args = std::env::args_os().skip(1).map(|a| -> Result<String> {
        let s = a.into_string().map_err(|_| "аргумент не в UTF-8")?;
        used = used.saturating_add(s.len() + 1);
        if used > MAX_INPUT {
            return Err("ограничение аргументов: 64 КиБ".into());
        }
        if s.contains(['\n', '\r']) {
            return Err("один аргумент — одна глава".into());
        }
        Ok(s)
    });
    while let Some(a) = args.next() {
        let arg = a?;
        match arg.as_str() {
            "-h" | "--help" => return Ok(HELP.to_string()),
            "--stdin" if !stdin => stdin = true,
            "--starts" if !starts => starts = true,
            "--ffmetadata" if !metadata => metadata = true,
            "--total" if total.is_none() => {
                total = Some(seconds(
                    &args.next().ok_or("укажите длительность после --total")??,
                )?)
            }
            v if v.starts_with('-') => {
                return Err("неизвестный или повторный параметр; см. --help".into())
            }
            _ => rows.push(arg),
        }
    }
    if !rows.is_empty() && stdin {
        return Err("выберите аргументы или --stdin".into());
    }
    if starts && total.is_none() {
        return Err("--starts требует --total".into());
    }
    let input = if rows.is_empty() {
        read_lines(tty)?
    } else {
        rows.join("\n")
    };
    let list = parse(&input, starts, total)?;
    // ffmetadata readers can join a physical line ending in a backslash,
    // even when that backslash itself is escaped. Never emit a merged chapter.
    if metadata {
        if let Some(c) = list.iter().find(|c| c.title.ends_with('\\')) {
            return Err(format!(
                "строка {}: для FFmetadata уберите обратную косую черту в конце заголовка",
                c.line
            ));
        }
    }
    if tty && std::env::args_os().len() == 1 {
        eprintln!(
            "Готово: {} глав, длительность {}.",
            list.len(),
            clock(list.last().unwrap().end)
        );
    }
    Ok(render(&list, metadata))
}
fn main() {
    let tty = io::stdin().is_terminal();
    let failed = match run(tty) {
        Ok(s) => io::stdout().write_all(s.as_bytes()).is_err(),
        Err(e) => {
            eprintln!("Ошибка: {e}");
            true
        }
    };
    if tty && std::env::args_os().len() == 1 {
        eprintln!("Нажмите Enter для выхода.");
        let _ = io::stdin().lock().take(256).read_line(&mut String::new());
    }
    if failed {
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip_every_second() {
        for n in 0..=WEEK {
            assert_eq!(seconds(&clock(n)).unwrap(), n);
        }
    }
    #[test]
    fn examples_roundtrip() {
        let durations = include_str!("../examples/segments.txt");
        let starts = include_str!("../examples/starts.txt");
        assert_eq!(
            render(&parse(durations, false, Some(340)).unwrap(), false),
            starts
        );
        assert_eq!(
            render(&parse(starts, true, Some(340)).unwrap(), false),
            starts
        );
        assert!(parse(durations, false, Some(339)).is_err());
    }
    #[test]
    fn invalid_input_fails_without_partial_output() {
        for bad in [
            "12",
            "1:3",
            "12:60",
            "3:71:04",
            "1:1:03",
            "-1:00",
            "168:00:01",
            "11111111111111111111111:00",
        ] {
            assert!(seconds(bad).is_err(), "{bad}");
        }
        for s in [
            "00:00 A\n00:10 B",
            "00:01 A\n00:20 B\n00:40 C",
            "00:00 A\n00:10 B\n00:10 C",
            "00:00 A\n00:10 B\n00:25 C",
            "00:00 A\n00:10 B\n00:35 C",
            "00:00 A\n00:10 B\n00:20",
        ] {
            assert!(parse(s, true, Some(30)).is_err(), "{s}");
        }
        assert!(parse("0:00 A\n0:10 B\n0:20 C", true, None).is_err());
    }
    #[test]
    fn metadata_escaped_and_last_end_preserved() {
        let c = parse("00:10 A #2;=\\test\n00:11 B\n00:12 C", false, None).unwrap();
        let data = render(&c, true);
        assert!(data.starts_with(";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1\nSTART=0\nEND=10\n"));
        assert!(data.contains(r"title=A \#2\;\=\\"));
        assert!(data.ends_with("START=21\nEND=33\ntitle=C\n"));
    }
}
