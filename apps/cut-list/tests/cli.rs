use std::io::Write;
use std::process::{Command, Stdio};
fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cut-list"))
}
#[test]
fn ordinary_project() {
    let r = cli()
        .args(["--stock", "2400", "--kerf", "3", "1200x2", "900x2", "280x2"])
        .output()
        .unwrap();
    assert!(r.status.success());
    let s = String::from_utf8(r.stdout).unwrap();
    assert!(s.contains("Заготовок: 2 × 2400 мм"));
    assert!(s.contains("Остатки: 22 мм"));
    assert!(s.contains("потери на пропилы: 18 мм"));
}
#[test]
fn json_pipe_mm_to_microns() {
    let mut p = cli()
        .args(["--stock", "100", "--kerf", "0.1", "--json", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    p.stdin
        .take()
        .unwrap()
        .write_all("\u{feff}# список\r\n49,95×2\r\n".as_bytes())
        .unwrap();
    let out = p.wait_with_output().unwrap();
    assert!(out.status.success());
    let s = String::from_utf8(out.stdout).unwrap();
    assert!(s.contains("\"kerf_loss_um\":100"));
    assert!(s.contains("\"remainder_um\":0"));
    assert!(s.contains("\"stock_count\":1"));
}
#[test]
fn no_partial_plan_for_oversize_part() {
    let e = cli()
        .args(["--stock", "100", "20x5", "101"])
        .output()
        .unwrap();
    assert_eq!(e.status.code(), Some(2));
    assert!(e.stdout.is_empty());
}
