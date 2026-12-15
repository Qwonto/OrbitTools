use std::fmt::Write as _;
use std::io::{self, BufRead, IsTerminal, Read, Write};
type Result<T> = std::result::Result<T, String>;
const MAX_BYTES: usize = 65_536;
const MAX_PIECES: usize = 2_000;
const EXACT_LIMIT: usize = 32;
const MAX_NODES: usize = 150_000;
const HELP: &str = r#"Cut List · раскрой реек одинаковой длины

  cut-list --stock 2400 --kerf 3 1200x2 900x2 280x2
  cut-list --stock 2400 --kerf 3 --stdin --json < rails.txt
  cut-list             диалог в терминале

--stock   длина одной заготовки в мм
--kerf    ширина пропила в мм, по умолчанию 0
--stdin   длины деталей через пробел или перевод строки, например 300.5x3
--json    машиночитаемый результат, длины в целых микрометрах

До 2000 деталей. Приближённый вариант отмечается отдельно.
Результат — расчёт расхода, а не инструкция по работе с инструментом.
"#;

fn number(s: &str) -> Result<u64> {
    if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) {
        return Err("ожидается неотрицательное число".into());
    }
    s.parse().map_err(|_| "слишком большое число".into())
}
fn length(s: &str) -> Result<u64> {
    let (a, b) = match s.split_once(['.', ',']) {
        Some((a, b)) if (1..=3).contains(&b.len()) => {
            (a, number(b)? * 10u64.pow(3 - b.len() as u32))
        }
        None => (s, 0),
        _ => return Err("укажите до трёх знаков после разделителя".into()),
    };
    let whole = number(a)?;
    if whole > 1_000_000 || whole == 1_000_000 && b != 0 {
        return Err("длина не больше 1 000 000 мм".into());
    }
    Ok(whole * 1000 + b)
}
fn mm(microns: u64) -> String {
    let s = format!("{}.{:03}", microns / 1000, microns % 1000);
    s.trim_end_matches('0').trim_end_matches('.').into()
}

// Each requested piece must fit and leave enough material for a cut.
// If it uses the remaining length exactly, there is no final cut.
fn after(free: u64, piece: u64, kerf: u64) -> Option<u64> {
    if piece == free {
        Some(0)
    } else {
        free.checked_sub(piece + kerf)
    }
}
fn parse(input: &str, stock: u64, kerf: u64) -> Result<Vec<u64>> {
    if stock == 0 || kerf >= stock {
        return Err("заготовка должна быть длиннее пропила и больше нуля".into());
    }
    let mut parts = Vec::new();
    for (i, line) in input.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.split('#').next().unwrap_or("");
        for token in line.split_whitespace() {
            let (len, qty) = match token.split_once(['x', 'X', '×']) {
                Some((a, b)) => (length(a)?, number(b)?),
                None => (length(token)?, 1),
            };
            if len == 0 || qty == 0 {
                return Err(format!(
                    "строка {}: длина и количество должны быть положительными",
                    i + 1
                ));
            }
            if after(stock, len, kerf).is_none() {
                return Err(format!(
                    "строка {}: деталь {} мм не помещается с учётом пропила",
                    i + 1,
                    mm(len)
                ));
            }
            if qty > (MAX_PIECES - parts.len()) as u64 {
                return Err("больше 2000 деталей".into());
            }
            parts.resize(parts.len() + qty as usize, len);
        }
    }
    if parts.is_empty() {
        return Err("нет размеров деталей".into());
    }
    parts.sort_unstable_by(|a, b| b.cmp(a));
    Ok(parts)
}

#[derive(Clone, Debug)]
struct Board {
    remaining: u64,
    pieces: Vec<u64>,
    cuts: u64,
}
impl Board {
    fn new(stock: u64) -> Self {
        Self {
            remaining: stock,
            pieces: Vec::new(),
            cuts: 0,
        }
    }
    fn place(&mut self, len: u64, left: u64) {
        if self.remaining != len {
            self.cuts += 1;
        }
        self.remaining = left;
        self.pieces.push(len);
    }
}
#[derive(Debug)]
struct Plan {
    boards: Vec<Board>,
    proven: bool,
    lower_bound: usize,
}
fn greedy(parts: &[u64], stock: u64, kerf: u64) -> Vec<Board> {
    let mut boards: Vec<Board> = Vec::new();
    for &piece in parts {
        let tightest = boards
            .iter()
            .enumerate()
            .filter_map(|(i, b)| after(b.remaining, piece, kerf).map(|r| (r, i)))
            .min();
        if let Some((left, i)) = tightest {
            boards[i].place(piece, left);
        } else {
            let mut board = Board::new(stock);
            board.place(piece, after(stock, piece, kerf).unwrap());
            boards.push(board);
        }
    }
    boards
}
// A node budget, not elapsed time, keeps the same input deterministic.
#[derive(PartialEq, Eq)]
enum Search {
    Fit,
    Impossible,
    Limit,
}
fn exact(parts: &[u64], boards: &mut [Board], kerf: u64, budget: &mut usize) -> Search {
    if parts.is_empty() {
        return Search::Fit;
    }
    if *budget == 0 {
        return Search::Limit;
    }
    *budget -= 1;
    let piece = parts[0];
    for i in 0..boards.len() {
        let old = boards[i].remaining;
        // Bins with the same remaining length are equivalent for feasibility.
        if boards[..i].iter().any(|b| b.remaining == old) {
            continue;
        }
        let Some(left) = after(old, piece, kerf) else {
            continue;
        };
        let cuts = boards[i].cuts;
        boards[i].place(piece, left);
        match exact(&parts[1..], boards, kerf, budget) {
            Search::Impossible => {}
            found => return found,
        }
        boards[i].remaining = old;
        boards[i].cuts = cuts;
        boards[i].pieces.pop();
    }
    Search::Impossible
}
fn solve(parts: &[u64], stock: u64, kerf: u64) -> Plan {
    let candidate = greedy(parts, stock, kerf);
    // Each stock can avoid at most one final cut; the combined capacity
    // including that credit makes this a valid (not necessarily tight) bound.
    let mut lower =
        (parts.iter().sum::<u64>() + kerf * parts.len() as u64).div_ceil(stock + kerf) as usize;
    if parts.len() <= EXACT_LIMIT {
        let mut budget = MAX_NODES;
        while lower < candidate.len() {
            let mut boards = vec![Board::new(stock); lower];
            match exact(parts, &mut boards, kerf, &mut budget) {
                Search::Fit => {
                    return Plan {
                        boards,
                        proven: true,
                        lower_bound: lower,
                    }
                }
                Search::Impossible => lower += 1,
                Search::Limit => break,
            }
        }
    }
    Plan {
        proven: lower == candidate.len(),
        boards: candidate,
        lower_bound: lower,
    }
}
fn render(plan: &Plan, stock: u64, kerf: u64, json: bool) -> String {
    let mut out = String::new();
    let count = plan.boards.len();
    let remnants = plan.boards.iter().map(|b| b.remaining).sum::<u64>();
    let cuts = plan.boards.iter().map(|b| b.cuts).sum::<u64>();
    let pieces = plan.boards.iter().map(|b| b.pieces.len()).sum::<usize>();
    let loss = cuts * kerf;
    if json {
        write!(out,"{{\"stock_um\":{stock},\"kerf_um\":{kerf},\"stock_count\":{count},\"piece_count\":{pieces},\"minimum_proven\":{},\"lower_bound\":{},\"cuts\":{cuts},\"kerf_loss_um\":{loss},\"remainder_um\":{remnants},\"boards\":[",plan.proven,plan.lower_bound).unwrap();
    } else {
        writeln!(
            out,
            "Заготовок: {count} × {} мм  ·  деталей: {pieces}  ·  пропил: {} мм",
            mm(stock),
            mm(kerf)
        )
        .unwrap();
        if plan.proven {
            writeln!(
                out,
                "Минимум по числу заготовок подтверждён для этой модели."
            )
            .unwrap();
        } else {
            writeln!(
                out,
                "Приближённый план. Нижняя граница: {} заготовок.",
                plan.lower_bound
            )
            .unwrap();
        }
    }
    for (i, b) in plan.boards.iter().enumerate() {
        if json {
            if i > 0 {
                out.push(',');
            }
            write!(
                out,
                "{{\"pieces_um\":{:?},\"cuts\":{},\"remainder_um\":{}}}",
                b.pieces, b.cuts, b.remaining
            )
            .unwrap();
        } else {
            let row = b
                .pieces
                .iter()
                .map(|&v| mm(v))
                .collect::<Vec<_>>()
                .join(" + ");
            writeln!(
                out,
                "  {}. {row}  ·  пропилов: {}  ·  остаток: {} мм",
                i + 1,
                b.cuts,
                mm(b.remaining)
            )
            .unwrap();
        }
    }
    if json {
        out.push_str("]}\n");
    } else {
        writeln!(
            out,
            "Остатки: {} мм  ·  потери на пропилы: {} мм",
            mm(remnants),
            mm(loss)
        )
        .unwrap();
    }
    out
}
fn prompt(message: &str) -> Result<String> {
    eprintln!("{message}");
    let mut s = String::new();
    io::stdin()
        .lock()
        .take(128)
        .read_line(&mut s)
        .map_err(|_| "не удалось прочесть число")?;
    if s.len() >= 128 {
        return Err("слишком длинная запись".into());
    }
    Ok(s.trim().to_owned())
}
fn read_lines(tty: bool) -> Result<String> {
    let mut input = io::stdin().lock().take((MAX_BYTES + 1) as u64);
    let mut buf = String::new();
    if tty {
        eprintln!(
            "Размеры деталей в мм, например 1200x2 900x2 280x2. Пустая строка завершает ввод."
        );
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
    if buf.len() > MAX_BYTES {
        return Err("ограничение ввода: 64 КиБ".into());
    }
    Ok(buf)
}
fn run(tty: bool) -> Result<String> {
    let (mut stock, mut kerf, mut stdin, mut json) = (None, None, false, false);
    let mut rows = Vec::new();
    let mut used = 0usize;
    let mut args = std::env::args_os().skip(1).map(|a| -> Result<String> {
        let s = a.into_string().map_err(|_| "аргумент не в UTF-8")?;
        used = used.saturating_add(s.len() + 1);
        if used > MAX_BYTES {
            return Err("ограничение аргументов: 64 КиБ".into());
        }
        if s.contains(['\n', '\r', '#']) {
            return Err("комментарии допустимы только в стандартном вводе".into());
        }
        Ok(s)
    });
    while let Some(a) = args.next() {
        let arg = a?;
        match arg.as_str() {
            "-h" | "--help" => return Ok(HELP.to_string()),
            "--stock" if stock.is_none() => {
                stock = Some(length(&args.next().ok_or("укажите --stock в мм")??)?)
            }
            "--kerf" if kerf.is_none() => {
                kerf = Some(length(&args.next().ok_or("укажите --kerf в мм")??)?)
            }
            "--stdin" if !stdin => stdin = true,
            "--json" if !json => json = true,
            s if s.starts_with('-') => {
                return Err("неизвестный параметр или отрицательная длина; см. --help".into())
            }
            _ => rows.push(arg),
        }
    }
    if stdin && !rows.is_empty() {
        return Err("выберите аргументы или --stdin".into());
    }
    if tty && std::env::args_os().len() == 1 {
        stock = Some(length(&prompt(
            "Cut List · длина одной заготовки в мм (например, 2400):",
        )?)?);
        let k = prompt("Ширина пропила в мм (Enter — 0):")?;
        if !k.is_empty() {
            kerf = Some(length(&k)?);
        }
    }
    let stock = stock.ok_or("укажите длину --stock в мм")?;
    let kerf = kerf.unwrap_or(0);
    let input = if rows.is_empty() {
        read_lines(tty)?
    } else {
        rows.join(" ")
    };
    let parts = parse(&input, stock, kerf)?;
    Ok(render(&solve(&parts, stock, kerf), stock, kerf, json))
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
    fn decimal_exactness() {
        assert_eq!(length("11.032").unwrap(), 11032);
        assert_eq!(length("0,03").unwrap(), 30);
        assert_eq!(mm(11000), "11");
        assert_eq!(mm(11010), "11.01");
        for bad in [
            "12.3456",
            "-0.1",
            "1,002.3",
            "1e3",
            "1000000.001",
            "18446744073709551616",
        ] {
            assert!(length(bad).is_err());
        }
    }
    #[test]
    fn exact_cover_charges_only_between_pieces() {
        let plan = solve(&[500, 497], 1000, 3);
        assert_eq!(plan.boards.len(), 1);
        assert_eq!(plan.boards[0].remaining, 0);
        assert_eq!(plan.boards[0].cuts, 1);
        let plan = solve(&[1000], 1000, 3);
        assert_eq!(plan.boards[0].cuts, 0);
        assert!(after(1000, 998, 3).is_none());
    }
    #[test]
    fn solver_improves_on_greedy() {
        let parts = [6, 5, 3, 2, 2, 2];
        assert_eq!(greedy(&parts, 10, 0).len(), 3);
        let plan = solve(&parts, 10, 0);
        assert_eq!(plan.boards.len(), 2);
        assert!(plan.proven);
    }
    #[test]
    fn tight_lower_bound_adjusts_for_impossible_targets() {
        let plan = solve(&[6, 6, 6], 10, 0);
        assert_eq!(
            (plan.boards.len(), plan.lower_bound, plan.proven),
            (3, 3, true)
        );
        let many = solve(&[6; 40], 10, 0);
        assert_eq!(
            (many.boards.len(), many.lower_bound, many.proven),
            (40, 24, false)
        );
    }
    #[test]
    fn impossible_and_large_requests_rejected() {
        for bad in [
            "0", "0x2", "99.9", "101", "2x0", "2x2001", "10x2x3", "x", "",
        ] {
            assert!(parse(bad, 100000, 1000).is_err(), "{bad}");
        }
        assert_eq!(
            parse("20x2 30×2 # rest", 100000, 1000).unwrap(),
            [30000, 30000, 20000, 20000]
        );
    }
    #[test]
    fn conserve_material_for_generated_inputs() {
        for k in 0..101u64 {
            let mut parts = (1..=36)
                .map(|i| (i * 353 + k * 197) % 800 + 1)
                .collect::<Vec<_>>();
            parts.sort_unstable_by(|a, b| b.cmp(a));
            let plan = solve(&parts, 1000, k);
            let mut got = Vec::new();
            for board in plan.boards {
                assert_eq!(
                    board.pieces.iter().sum::<u64>() + board.cuts * k + board.remaining,
                    1000
                );
                got.extend(board.pieces);
            }
            got.sort_unstable_by(|a, b| b.cmp(a));
            assert_eq!(got, parts);
        }
    }
}
