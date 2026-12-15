use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::{self, BufRead, IsTerminal, Read, Write};

type Result<T> = std::result::Result<T, String>;
const MAX_BYTES: usize = 65_536;
const MAX_PEOPLE: usize = 128;
const MAX_SUBTOTAL: u64 = 99_999_999_999;
const HELP: &str = r#"Receipt Split · разделить чек до копейки

  receipt-split 90.00 Alex:2 Bea Cam --tip 10% --paid Alex=99.00
  receipt-split --stdin --tip 5.00 --json < dinner.txt
  receipt-split                ввод по строкам в терминале или из канала

Строка: сумма Имя[:вес] Имя[:вес] ...  Пример: 12.90 Оля Илья:2
Сумма делится отдельно по каждой строке. По умолчанию вес 1.
--tip 12.50% или --tip 3.25: чаевые на весь чек.
--paid Имя=сумма: кто уже заплатил; укажите все внесённые суммы,
чтобы увидеть расчёт взаимных долгов. Это не платёжная программа.
Одна валюта, точность 0.01; деньги в JSON — целые сотые доли.
"#;

fn whole(s: &str) -> Result<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err("нужны десятичные цифры без знака".into());
    }
    s.parse().map_err(|_| "слишком большое число".into())
}

fn hundredths(s: &str, limit: u64) -> Result<u64> {
    let (a, b) = match s.split_once(['.', ',']) {
        Some((a, b)) if (1..=2).contains(&b.len()) => (
            a,
            if b.len() == 1 {
                whole(b)? * 10
            } else {
                whole(b)?
            },
        ),
        None => (s, 0),
        _ => return Err("ожидается сумма с 0–2 знаками после разделителя".into()),
    };
    let value = whole(a)?
        .checked_mul(100)
        .and_then(|v| v.checked_add(b))
        .ok_or("слишком большая сумма")?;
    if value > limit {
        return Err(format!("превышено ограничение {}", money(limit)));
    }
    Ok(value)
}
fn money(cents: u64) -> String {
    format!("{}.{:02}", cents / 100, cents % 100)
}

fn tip(s: &str, subtotal: u64) -> Result<u64> {
    if let Some(rate) = s.strip_suffix('%') {
        // MAX_SUBTOTAL × 10_000 fits u64; round half up once for the full check.
        let basis_points = hundredths(rate, 10_000)?;
        Ok((subtotal * basis_points + 5_000) / 10_000)
    } else {
        hundredths(s, MAX_SUBTOTAL)
    }
}

// Hamilton / largest remainder. Stable ties follow the order of the line.
fn apportion(total: u64, weights: &[u64]) -> Vec<u64> {
    let denominator: u128 = weights.iter().map(|&w| w as u128).sum();
    debug_assert!(denominator > 0);
    let mut shares = Vec::with_capacity(weights.len());
    let mut fractions = Vec::with_capacity(weights.len());
    let mut left = total;
    for (index, &weight) in weights.iter().enumerate() {
        let product = total as u128 * weight as u128;
        let floor = (product / denominator) as u64;
        shares.push(floor);
        fractions.push((index, product % denominator));
        left -= floor;
    }
    fractions.sort_by(|a, b| b.1.cmp(&a.1));
    for (i, _) in fractions.into_iter().take(left as usize) {
        shares[i] += 1;
    }
    shares
}

fn valid_name(s: &str) -> Result<()> {
    if s.is_empty()
        || s.chars().count() > 40
        || !s
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '’' | '\''))
        || s.starts_with("--")
    {
        return Err("имя: 1–40 букв, цифр, точек, дефисов, апострофов или подчёркиваний".into());
    }
    Ok(())
}
#[derive(Debug)]
struct Guest {
    name: String,
    base: u64,
    gratuity: u64,
    paid: u64,
}
impl Guest {
    fn due(&self) -> u64 {
        self.base + self.gratuity
    }
}
#[derive(Debug, PartialEq, Eq)]
struct Transfer {
    from: usize,
    to: usize,
    cents: u64,
}
#[derive(Debug)]
struct Bill {
    guests: Vec<Guest>,
    lines: usize,
    subtotal: u64,
    gratuity: u64,
    transfers: Option<Vec<Transfer>>,
}

fn settle(guests: &[Guest]) -> Vec<Transfer> {
    let mut debtors = Vec::<(usize, u64)>::new();
    let mut creditors = Vec::<(usize, u64)>::new();
    for (i, p) in guests.iter().enumerate() {
        if p.paid < p.due() {
            debtors.push((i, p.due() - p.paid));
        }
        if p.paid > p.due() {
            creditors.push((i, p.paid - p.due()));
        }
    }
    debtors.sort_by_key(|x| std::cmp::Reverse(x.1));
    creditors.sort_by_key(|x| std::cmp::Reverse(x.1));
    let mut transfers = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < debtors.len() && j < creditors.len() {
        let cents = debtors[i].1.min(creditors[j].1);
        transfers.push(Transfer {
            from: debtors[i].0,
            to: creditors[j].0,
            cents,
        });
        debtors[i].1 -= cents;
        creditors[j].1 -= cents;
        if debtors[i].1 == 0 {
            i += 1;
        }
        if creditors[j].1 == 0 {
            j += 1;
        }
    }
    debug_assert!(i == debtors.len() && j == creditors.len());
    transfers
}

fn parse_line(s: &str) -> Result<(u64, Vec<(&str, u64)>)> {
    let mut fields = s.split_whitespace();
    let value = hundredths(fields.next().ok_or("нет суммы")?, MAX_SUBTOTAL)?;
    if value == 0 {
        return Err("сумма позиции должна быть больше нуля".into());
    }
    let mut list = Vec::new();
    let mut seen = BTreeSet::new();
    for entry in fields {
        let (name, weight) = match entry.split_once(':') {
            Some((who, w)) => (who, whole(w)?),
            None => (entry, 1),
        };
        valid_name(name)?;
        if !(1..=1_000_000).contains(&weight) {
            return Err("вес: целое число от 1 до 1000000".into());
        }
        if !seen.insert(name.to_lowercase()) {
            return Err("одно имя дважды в одной позиции".into());
        }
        if list.len() >= MAX_PEOPLE {
            return Err("слишком много участников".into());
        }
        list.push((name, weight));
    }
    if list.is_empty() {
        return Err("укажите, на кого делить позицию".into());
    }
    Ok((value, list))
}

fn compute(input: &str, tip_arg: &str, paid: &[String]) -> Result<Bill> {
    let mut lookup = BTreeMap::<String, usize>::new();
    let mut guests = Vec::<Guest>::new();
    let mut subtotal = 0;
    let mut lines = 0usize;
    for (number, s) in input.lines().enumerate() {
        let s = s.strip_prefix('\u{feff}').unwrap_or(s);
        if s.trim().is_empty() || s.trim_start().starts_with('#') {
            continue;
        }
        lines += 1;
        if lines > 1000 {
            return Err("не больше 1000 позиций".into());
        }
        let (value, group) = parse_line(s).map_err(|e| format!("строка {}: {e}", number + 1))?;
        subtotal += value;
        if subtotal > MAX_SUBTOTAL {
            return Err(format!(
                "чек до чаевых не должен превышать {}",
                money(MAX_SUBTOTAL)
            ));
        }
        let shares = apportion(value, &group.iter().map(|p| p.1).collect::<Vec<_>>());
        for ((name, _), cents) in group.into_iter().zip(shares) {
            let index = *lookup.entry(name.to_lowercase()).or_insert_with(|| {
                guests.push(Guest {
                    name: name.to_string(),
                    base: 0,
                    gratuity: 0,
                    paid: 0,
                });
                guests.len() - 1
            });
            if guests.len() > MAX_PEOPLE {
                return Err("не более 128 участников".into());
            }
            if guests[index].name != name {
                return Err(format!(
                    "строка {}: используйте одинаковый регистр имени",
                    number + 1
                ));
            }
            guests[index].base += cents;
        }
    }
    if guests.len() < 2 {
        return Err("нужны хотя бы два разных участника".into());
    }
    let gratuity = tip(tip_arg, subtotal)?;
    let tips = apportion(gratuity, &guests.iter().map(|p| p.base).collect::<Vec<_>>());
    for (guest, amount) in guests.iter_mut().zip(tips) {
        guest.gratuity = amount;
    }
    let transfers = if !paid.is_empty() {
        let mut seen = BTreeSet::new();
        let mut total_paid = 0;
        for entry in paid {
            let (who, amount) = entry.split_once('=').ok_or("ожидается --paid Имя=сумма")?;
            valid_name(who)?;
            let index = *lookup
                .get(&who.to_lowercase())
                .ok_or("заплатил участник, которого нет в чеке")?;
            if guests[index].name != who {
                return Err("проверьте регистр имени в --paid".into());
            }
            if !seen.insert(index) {
                return Err("повторная запись --paid: сложите суммы одного человека".into());
            }
            let cents = hundredths(amount, MAX_SUBTOTAL * 2)?;
            total_paid += cents;
            guests[index].paid = cents;
        }
        if total_paid != subtotal + gratuity {
            return Err(format!(
                "уже оплачено {}, а с чаевыми нужно {}",
                money(total_paid),
                money(subtotal + gratuity)
            ));
        }
        Some(settle(&guests))
    } else {
        None
    };
    Ok(Bill {
        guests,
        lines,
        subtotal,
        gratuity,
        transfers,
    })
}
fn render(b: &Bill, json: bool) -> String {
    let mut out = String::new();
    let total = b.subtotal + b.gratuity;
    if json {
        write!(out,"{{\"items\":{},\"subtotal_cents\":{},\"tip_cents\":{},\"total_cents\":{total},\"participants\":[",b.lines,b.subtotal,b.gratuity).unwrap();
    } else {
        writeln!(
            out,
            "Чек {}  +  чаевые {}  =  {}  ·  позиций: {}",
            money(b.subtotal),
            money(b.gratuity),
            money(total),
            b.lines
        )
        .unwrap();
        writeln!(out, "\nДоли с учётом чаевых").unwrap();
    }
    for (i, p) in b.guests.iter().enumerate() {
        if json {
            // Names allow only alphanumerics and safe punctuation, not quotes or backslashes.
            if i != 0 {
                out.push(',');
            }
            let paid = if b.transfers.is_some() {
                p.paid.to_string()
            } else {
                "null".into()
            };
            write!(out,"{{\"name\":\"{}\",\"base_cents\":{},\"tip_cents\":{},\"due_cents\":{},\"paid_cents\":{paid}}}",p.name,p.base,p.gratuity,p.due()).unwrap();
        } else {
            write!(
                out,
                "  {}  {} + {} = {}",
                p.name,
                money(p.base),
                money(p.gratuity),
                money(p.due())
            )
            .unwrap();
            if b.transfers.is_some() {
                write!(out, "  ·  внесено {}", money(p.paid)).unwrap();
            }
            out.push('\n');
        }
    }
    if json {
        out.push_str("],\"transfers\":");
    }
    if let Some(transfers) = &b.transfers {
        if json {
            out.push('[');
        } else if transfers.is_empty() {
            writeln!(out, "\nВсе рассчитались.").unwrap();
        } else {
            writeln!(out, "\nКто кому должен").unwrap();
        }
        for (i, t) in transfers.iter().enumerate() {
            let from = &b.guests[t.from].name;
            let to = &b.guests[t.to].name;
            if json {
                if i != 0 {
                    out.push(',');
                }
                write!(
                    out,
                    "{{\"from\":\"{from}\",\"to\":\"{to}\",\"cents\":{}}}",
                    t.cents
                )
                .unwrap();
            } else {
                writeln!(out, "  {from} → {to}  {}", money(t.cents)).unwrap();
            }
        }
        if json {
            out.push(']');
        }
    } else if json {
        out.push_str("null");
    }
    if json {
        out.push_str("}\n");
    }
    out
}

fn read_lines(tty: bool) -> Result<String> {
    let mut input = io::stdin().lock().take((MAX_BYTES + 1) as u64);
    let mut buf = String::new();
    if tty {
        eprintln!("Receipt Split · введите сумму и участников для каждой позиции.\nПример: 12.90 Оля Илья:2\nПустая строка завершает ввод.");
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
    if buf.len() > MAX_BYTES {
        return Err("ограничение ввода: 64 КиБ".into());
    }
    Ok(buf)
}

fn run(tty: bool) -> Result<String> {
    let mut tip_arg = None;
    let mut positional = Vec::new();
    let mut paid = Vec::new();
    let mut json = false;
    let mut stdin = false;
    let mut used = 0usize;
    let mut args = std::env::args_os().skip(1).map(|a| -> Result<String> {
        let s = a.into_string().map_err(|_| "аргумент не в UTF-8")?;
        used = used.saturating_add(s.len() + 1);
        if used > MAX_BYTES {
            return Err("ограничение аргументов: 64 КиБ".into());
        }
        if s.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err("в одном аргументе недопустимы пробелы или управляющие символы".into());
        }
        Ok(s)
    });
    while let Some(arg) = args.next() {
        let arg = arg?;
        match arg.as_str() {
            "--help" | "-h" => return Ok(HELP.to_string()),
            "--tip" if tip_arg.is_none() => {
                tip_arg = Some(args.next().ok_or("укажите сумму или процент чаевых")??)
            }
            "--paid" => paid.push(args.next().ok_or("ожидается Имя=сумма")??),
            "--json" if !json => json = true,
            "--stdin" if !stdin => stdin = true,
            s if s.starts_with("--") => {
                return Err("неизвестный или повторный параметр; см. --help".into())
            }
            _ => positional.push(arg),
        }
    }
    if stdin && !positional.is_empty() {
        return Err("выберите аргументы или --stdin".into());
    }
    let input = if positional.is_empty() {
        read_lines(tty)?
    } else {
        positional.join(" ")
    };
    if tty && std::env::args_os().len() == 1 {
        eprintln!("Чаевые (например, 10% или 1.50; Enter — без чаевых):");
        let mut line = String::new();
        io::stdin()
            .lock()
            .take(128)
            .read_line(&mut line)
            .map_err(|_| "не удалось прочесть чаевые")?;
        if line.len() >= 128 {
            return Err("слишком длинная запись чаевых".into());
        }
        if !line.trim().is_empty() {
            tip_arg = Some(line.trim().to_owned());
        }
    }
    let bill = compute(&input, tip_arg.as_deref().unwrap_or("0"), &paid)?;
    Ok(render(&bill, json))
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
    fn unit_input_is_strict() {
        assert_eq!(hundredths("12,3", MAX_SUBTOTAL).unwrap(), 1230);
        assert_eq!(hundredths("00.03", MAX_SUBTOTAL).unwrap(), 3);
        for bad in [
            "12.345",
            "1.",
            "-1",
            "1.2.3",
            "1,250.00",
            "NaN",
            "18446744073709551615",
            "1.00%",
            "1e3",
            "1 000",
        ] {
            assert!(hundredths(bad, MAX_SUBTOTAL).is_err(), "{bad}");
        }
        assert!(tip("100.01%", 100).is_err());
        assert_eq!(tip("12.50%", 4).unwrap(), 1);
    }
    #[test]
    fn largest_remainder_stable_tie() {
        assert_eq!(apportion(1000, &[1, 1, 1]), [334, 333, 333]);
        assert_eq!(apportion(2, &[1, 1, 1]), [1, 1, 0]);
        assert_eq!(apportion(0, &[1, 1, 1]), [0, 0, 0]);
        assert_eq!(apportion(3, &[1, 0, 2]), [1, 0, 2]);
    }
    #[test]
    fn high_and_weighted_amounts_preserve_cents() {
        for n in 1..=128 {
            let w = (1..=n).map(|k| k * k * 11).collect::<Vec<u64>>();
            let weight_sum = w.iter().map(|&v| v as u128).sum::<u128>();
            for amount in [0, 1, 2, 7, 48, 1001, 500003, MAX_SUBTOTAL] {
                let got = apportion(amount, &w);
                assert_eq!(got.iter().sum::<u64>(), amount);
                for (i, part) in got.iter().enumerate() {
                    let before_round = w[i] as u128 * amount as u128;
                    assert!((*part as u128 * weight_sum).abs_diff(before_round) < weight_sum);
                }
            }
        }
        let max = compute("999999999.99 A:1000000 B", "100%", &[]).unwrap();
        assert_eq!(
            max.guests.iter().map(|p| p.due()).sum::<u64>(),
            MAX_SUBTOTAL * 2
        );
    }
    #[test]
    fn itemized_dinner() {
        let x = compute(
            include_str!("../examples/dinner.txt"),
            "10%",
            &["Alex=60.38".into()],
        )
        .unwrap();
        assert_eq!((x.subtotal, x.gratuity), (5489, 549));
        assert_eq!(
            x.guests.iter().map(|p| p.base).collect::<Vec<_>>(),
            [2033, 2373, 1083]
        );
        assert_eq!(
            x.guests.iter().map(|p| p.due()).collect::<Vec<_>>(),
            [2236, 2611, 1191]
        );
        assert_eq!(
            x.transfers.unwrap(),
            [
                Transfer {
                    from: 1,
                    to: 0,
                    cents: 2611
                },
                Transfer {
                    from: 2,
                    to: 0,
                    cents: 1191
                }
            ]
        );
    }
    #[test]
    fn settle_multiple_payers() {
        let bill = compute(
            "100 A B C D",
            "0",
            &["A=50".into(), "B=35".into(), "C=15".into()],
        )
        .unwrap();
        assert_eq!(
            bill.transfers.unwrap(),
            [
                Transfer {
                    from: 3,
                    to: 0,
                    cents: 2500
                },
                Transfer {
                    from: 2,
                    to: 1,
                    cents: 1000
                }
            ]
        );
    }
    #[test]
    fn reject_bad_inputs() {
        for bad in [
            "0 A B",
            "1 A",
            "1 A A",
            "1 A a",
            "1 A:0 B",
            "1 A:1.2 B",
            "1 A:1000001 B",
            "1 A: B",
            "1 A B\n1 a",
            "1 A B\n999999999.99 B",
            "2 A B\n1",
        ] {
            assert!(compute(bad, "0", &[]).is_err(), "{bad}");
        }
        for payments in [
            vec!["A=1".into()],
            vec!["A=5".into(), "A=5".into()],
            vec!["Unknown=10".into()],
        ] {
            assert!(compute("10 A B", "0", &payments).is_err());
        }
    }
}
