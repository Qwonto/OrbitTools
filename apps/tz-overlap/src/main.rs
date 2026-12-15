use std::fmt::Write as _;
use std::io::{self, BufRead, IsTerminal, Read, Write};

const DAY: i32 = 1440;
const LIMIT: usize = 65_536;
const HELP: &str = r#"TZ Overlap · общее рабочее время

  tz-overlap [--min 45] [--date 2027-01-19] [--json] "A +02:00 09:00-18:00" "B -05:00 08:00-17:00"
  tz-overlap --stdin [--min 45] [--date YYYY-MM-DD] [--json] < shifts.txt
  tz-overlap                     диалог в терминале или строки из канала

Строка: имя ±ЧЧ:ММ ЧЧ:ММ-ЧЧ:ММ[,ЧЧ:ММ-ЧЧ:ММ…]. Смещение Z = +00:00.
График повторяется каждые сутки. Для целых суток: 00:00-24:00.
Встреча длится минимум --min минут (по умолчанию 1). D = сутки UTC,
в которые начинается общее окно. --date задаёт дату этих суток.
Переходы на летнее время и дни недели не рассчитываются.
"#;

type Result<T> = std::result::Result<T, String>;

fn digits(s: &str, len: usize) -> Result<i32> {
    if s.len() != len || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err("некорректное число".into());
    }
    s.parse().map_err(|_| "слишком большое число".into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Date {
    y: i32,
    m: i32,
    d: i32,
}
impl Date {
    fn parse(s: &str) -> Result<Self> {
        let v: Vec<_> = s.split('-').collect();
        if v.len() != 3 {
            return Err("ожидается дата ГГГГ-ММ-ДД".into());
        }
        let date = Self {
            y: digits(v[0], 4)?,
            m: digits(v[1], 2)?,
            d: digits(v[2], 2)?,
        };
        if !(2..=9998).contains(&date.y)
            || !(1..=12).contains(&date.m)
            || !(1..=date.days()).contains(&date.d)
        {
            return Err("нужна существующая дата с годом 0002–9998".into());
        }
        Ok(date)
    }
    fn days(self) -> i32 {
        match self.m {
            4 | 6 | 9 | 11 => 30,
            2 if self.y % 400 == 0 || (self.y % 4 == 0 && self.y % 100 != 0) => 29,
            2 => 28,
            _ => 31,
        }
    }
    fn shifted(mut self, delta: i32) -> String {
        self.d += delta;
        if self.d < 1 {
            self.m -= 1;
            if self.m == 0 {
                self.m = 12;
                self.y -= 1;
            }
            self.d += self.days();
        } else if self.d > self.days() {
            self.d -= self.days();
            self.m += 1;
            if self.m == 13 {
                self.m = 1;
                self.y += 1;
            }
        }
        format!("{:04}-{:02}-{:02}", self.y, self.m, self.d)
    }
}

fn stamp(minute: i32, anchor: Option<Date>) -> String {
    let delta = minute.div_euclid(DAY);
    let time = minute.rem_euclid(DAY);
    let date = match anchor {
        Some(d) => d.shifted(delta),
        None if delta == 0 => "D".to_owned(),
        None => format!("D{delta:+}"),
    };
    format!("{date} {:02}:{:02}", time / 60, time % 60)
}

fn clock(s: &str, end: bool) -> Result<i32> {
    let (a, b) = s.split_once(':').ok_or("используйте ЧЧ:ММ")?;
    let (h, m) = (digits(a, 2)?, digits(b, 2)?);
    if h < 24 && m < 60 || end && h == 24 && m == 0 {
        Ok(h * 60 + m)
    } else {
        Err("время вне диапазона".into())
    }
}

fn offset(s: &str) -> Result<i32> {
    if s == "Z" {
        return Ok(0);
    }
    let val = if let Some(t) = s.strip_prefix('+') {
        clock(t, false)?
    } else if let Some(t) = s.strip_prefix('-') {
        -clock(t, false)?
    } else {
        return Err("нужно явное смещение ±ЧЧ:ММ или Z".into());
    };
    if val.abs() > 840 {
        return Err("допустимы смещения от −14:00 до +14:00".into());
    }
    Ok(val)
}

fn offset_label(offset: i32) -> String {
    format!(
        "{}{:02}:{:02}",
        if offset < 0 { '-' } else { '+' },
        offset.abs() / 60,
        offset.abs() % 60
    )
}

#[derive(Debug)]
struct Person {
    name: String,
    offset: i32,
    open: [bool; DAY as usize],
}

fn person(row: &str) -> Result<Person> {
    if row.chars().any(|c| {
        (c.is_control() && c != '\t')
            || matches!(c,'\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    }) {
        return Err("управляющие символы недопустимы".into());
    }
    let mut fields: Vec<_> = row.split_whitespace().collect();
    if fields.len() < 3 {
        return Err("ожидаются имя, смещение и интервалы".into());
    }
    let ranges = fields.pop().unwrap();
    let shift = offset(fields.pop().unwrap())?;
    let name = fields.join(" ");
    if name.chars().count() > 64 {
        return Err("не больше 64 символов в имени".into());
    }
    let mut open = [false; DAY as usize];
    for (i, s) in ranges.split(',').enumerate() {
        if i >= 16 {
            return Err("не больше 16 интервалов на человека".into());
        }
        let (a, b) = s.split_once('-').ok_or("ожидается интервал ЧЧ:ММ-ЧЧ:ММ")?;
        let (start, mut end) = (clock(a, false)?, clock(b, true)?);
        if start == end {
            return Err("нулевой интервал: для суток введите 00:00-24:00".into());
        }
        if end < start {
            end += DAY;
        }
        for minute in start..end {
            open[(minute - shift).rem_euclid(DAY) as usize] = true;
        }
    }
    Ok(Person {
        name,
        offset: shift,
        open,
    })
}

fn people(rows: &[String]) -> Result<Vec<Person>> {
    let mut entries = Vec::<Person>::new();
    let mut names = std::collections::BTreeSet::new();
    for (index, row) in rows.iter().enumerate() {
        let row = row.strip_prefix('\u{feff}').unwrap_or(row);
        if row.trim().is_empty() || row.trim_start().starts_with('#') {
            continue;
        }
        if entries.len() == 128 {
            return Err("допустимо до 128 участников".into());
        }
        let p = person(row).map_err(|e| format!("строка {}: {e}", index + 1))?;
        if !names.insert(p.name.to_lowercase()) {
            return Err(format!("строка {}: повтор имени", index + 1));
        }
        entries.push(p);
    }
    if entries.len() < 2 {
        return Err("укажите хотя бы двух участников".into());
    }
    Ok(entries)
}

#[derive(Debug, PartialEq, Eq)]
struct Window {
    start: i32,
    end: i32,
}
impl Window {
    fn latest(&self, minimum: i32) -> i32 {
        if self.end - self.start == DAY {
            DAY - 1
        } else {
            self.end - minimum
        }
    }
}
fn windows(people: &[Person], minimum: i32) -> Vec<Window> {
    let open: [bool; DAY as usize] = std::array::from_fn(|i| people.iter().all(|p| p.open[i]));
    if open.iter().all(|&x| x) {
        return vec![Window { start: 0, end: DAY }];
    }
    let mut result = Vec::new();
    for start in 0..DAY {
        if !open[start as usize] || open[(start - 1).rem_euclid(DAY) as usize] {
            continue;
        }
        // One circular interval can cross midnight; never split a valid meeting.
        let mut end = start + 1;
        while open[end.rem_euclid(DAY) as usize] {
            end += 1;
        }
        if end - start >= minimum {
            result.push(Window { start, end });
        }
    }
    result
}
fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
}
fn render(people: &[Person], minimum: i32, date: Option<Date>, json: bool) -> String {
    let wins = windows(people, minimum);
    let mut out = String::new();
    if json {
        write!(
            out,
            "{{\"min_minutes\":{minimum},\"utc_anchor\":{},\"windows\":[",
            quoted(&date.map(|d| d.shifted(0)).unwrap_or_else(|| "D".into()))
        )
        .unwrap();
    } else {
        writeln!(
            out,
            "Общих окон: {}  ·  встреча: {} мин  ·  фиксированные смещения",
            wins.len(),
            minimum
        )
        .unwrap();
        if wins.is_empty() {
            writeln!(out, "В указанных интервалах нет общего окна нужной длины.").unwrap();
        }
    }
    for (i, window) in wins.iter().enumerate() {
        let start = stamp(window.start, date);
        let end = stamp(window.end, date);
        let latest = stamp(window.latest(minimum), date);
        let duration = window.end - window.start;
        if json {
            if i != 0 {
                out.push(',');
            }
            write!(out,"{{\"start_utc\":\"{start}\",\"end_utc\":\"{end}\",\"minutes\":{duration},\"latest_start_utc\":\"{latest}\",\"local\":[").unwrap();
        } else {
            writeln!(out, "\nUTC  {start} → {end}  ·  {duration} мин").unwrap();
            writeln!(out, "Последний старт (UTC): {latest}").unwrap();
        }
        for (j, p) in people.iter().enumerate() {
            let from = stamp(window.start + p.offset, date);
            let until = stamp(window.end + p.offset, date);
            let label = offset_label(p.offset);
            if json {
                if j != 0 {
                    out.push(',');
                }
                write!(out,"{{\"name\":{},\"offset\":\"{label}\",\"start\":\"{from}\",\"end\":\"{until}\"}}",quoted(&p.name)).unwrap();
            } else {
                writeln!(out, "  {}  UTC{label}  {from} → {until}", p.name).unwrap();
            }
        }
        if json {
            out.push_str("]}");
        }
    }
    if json {
        out.push_str("]}\n");
    }
    out
}

fn read_rows(dialog: bool) -> Result<Vec<String>> {
    let mut input = io::stdin().lock().take((LIMIT + 1) as u64);
    let mut buf = String::new();
    if dialog {
        eprintln!("TZ Overlap · введите минимум две строки: Имя +02:00 09:00-18:00\nНочная смена: Ночь -04:00 21:00-05:00. Пустая строка завершает ввод.");
        loop {
            let before = buf.len();
            if input
                .read_line(&mut buf)
                .map_err(|_| "не удалось прочесть строку UTF-8")?
                == 0
                || buf[before..].trim().is_empty()
            {
                break;
            }
        }
    } else {
        input
            .read_to_string(&mut buf)
            .map_err(|_| "нужен текст UTF-8")?;
    }
    if buf.len() > LIMIT {
        return Err("ограничение ввода: 64 КиБ".into());
    }
    Ok(buf.lines().map(str::to_owned).collect())
}

fn run(dialog: bool) -> Result<String> {
    let mut rows = Vec::new();
    let mut json = false;
    let mut stdin = false;
    let mut date = None;
    let mut minimum = None;
    let mut total = 0usize;
    let mut args = std::env::args_os().skip(1).map(|a| {
        let s = a
            .into_string()
            .map_err(|_| "нужны аргументы UTF-8".to_owned())?;
        total = total.saturating_add(s.len() + 1);
        if total > LIMIT {
            return Err("ограничение аргументов: 64 КиБ".to_owned());
        }
        Ok(s)
    });
    while let Some(arg) = args.next() {
        let arg = arg?;
        match arg.as_str() {
            "-h" | "--help" => return Ok(HELP.to_string()),
            "--stdin" if !stdin => stdin = true,
            "--json" if !json => json = true,
            "--date" if date.is_none() => {
                date = Some(Date::parse(
                    &args.next().ok_or("после --date нужна дата")??,
                )?)
            }
            "--min" if minimum.is_none() => {
                let v = args.next().ok_or("после --min нужны минуты")??;
                let minutes = digits(&v, v.len())?;
                if !(1..=1440).contains(&minutes) {
                    return Err("длительность от 1 до 1440 минут".into());
                }
                minimum = Some(minutes);
            }
            s if s.starts_with("--") => {
                return Err("неизвестный или повторный параметр; см. --help".into())
            }
            _ => rows.push(arg),
        }
    }
    if !rows.is_empty() && stdin {
        return Err("выберите аргументы или --stdin".into());
    }
    if rows.is_empty() {
        rows = read_rows(dialog)?;
    }
    Ok(render(&people(&rows)?, minimum.unwrap_or(1), date, json))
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
    fn midnight_is_contiguous() {
        let p = [
            person("A +01:00 23:00-03:00").unwrap(),
            person("B -04:00 17:00-23:00").unwrap(),
        ];
        assert_eq!(
            windows(&p, 180),
            [Window {
                start: 1320,
                end: 1560
            }]
        );
        assert!(windows(&p, 241).is_empty());
    }
    #[test]
    fn split_shift_and_duplicate_spans() {
        let p = [
            person("A Z 09:00-12:00,10:00-13:00,14:00-16:00").unwrap(),
            person("B +05:30 15:30-21:00").unwrap(),
        ];
        assert_eq!(
            windows(&p, 90),
            [
                Window {
                    start: 600,
                    end: 780
                },
                Window {
                    start: 840,
                    end: 930
                }
            ]
        );
        assert_eq!(
            windows(&p, 91),
            [Window {
                start: 600,
                end: 780
            }]
        );
    }
    #[test]
    fn no_overlap_at_end_boundary() {
        assert!(windows(
            &[
                person("A Z 00:00-12:00").unwrap(),
                person("B Z 12:00-24:00").unwrap()
            ],
            1
        )
        .is_empty());
    }
    #[test]
    fn all_day_any_start() {
        let w = windows(
            &[
                person("A +14:00 00:00-24:00").unwrap(),
                person("B -11:30 00:00-24:00").unwrap(),
            ],
            1440,
        );
        assert_eq!(w[0].latest(1440), 1439);
    }
    #[test]
    fn bad_rows_rejected() {
        for s in [
            "A +14:01 09:00-18:00",
            "A Z 24:00-03:00",
            "A Z 09:00-09:00",
            "A Z 09:60-11:00",
            "A UTC 01:00-02:00",
            "A Z 1:00-03:00",
            "A Z 22:00-24:01",
            "A Z 09:00-17:00,",
        ] {
            assert!(person(s).is_err(), "{s}");
        }
        assert!(people(&["Оля Z 08:00-09:00".into(), "оля Z 08:00-10:00".into()]).is_err());
    }
    #[test]
    fn dates_and_rollover() {
        assert_eq!(
            stamp(-30, Some(Date::parse("2024-03-01").unwrap())),
            "2024-02-29 23:30"
        );
        assert_eq!(
            stamp(2880, Some(Date::parse("2026-12-31").unwrap())),
            "2027-01-02 00:00"
        );
        assert_eq!(stamp(-1, None), "D-1 23:59");
        assert!(Date::parse("2100-02-29").is_err());
        assert!(Date::parse("2000-02-29").is_ok());
    }
    #[test]
    fn meets_bruteforce_for_generated_schedules() {
        for k in 0..68 {
            let mut a = person("A Z 00:00-24:00").unwrap();
            let mut b = person("B Z 00:00-24:00").unwrap();
            for i in 0..1440 {
                a.open[i] = (i + 13 * k) % 361 < 278;
                b.open[i] = (i + 19 * k) % 253 < 206;
            }
            let p = [a, b];
            let duration = (1 + 7 * k % 120) as i32;
            let ws = windows(&p, duration);
            for start in 0..1440 {
                let expected = (start..start + duration)
                    .all(|minute| p.iter().all(|q| q.open[(minute % 1440) as usize]));
                let actual = ws.iter().any(|w| {
                    [start, start + DAY]
                        .iter()
                        .any(|s| *s >= w.start && *s <= w.latest(duration))
                });
                assert_eq!(actual, expected, "k={k} start={start}");
            }
        }
    }
}
