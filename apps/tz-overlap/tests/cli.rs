use std::io::Write;
use std::process::{Command, Stdio};
fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_tz-overlap"))
}
#[test]
fn print_local_dates() {
    let x = cli()
        .args([
            "--date",
            "2026-12-31",
            "--min",
            "90",
            "A +01:00 23:00-03:00",
            "B -04:00 17:00-23:00",
        ])
        .output()
        .unwrap();
    assert!(x.status.success());
    let out = String::from_utf8(x.stdout).unwrap();
    assert!(out.contains("2026-12-31 22:00 → 2027-01-01 02:00"));
    assert!(out.contains("2027-01-01 00:30"));
    assert!(out.contains("A  UTC+01:00  2026-12-31 23:00 → 2027-01-01 03:00"));
}
#[test]
fn bom_json_and_escapes() {
    let mut x = cli()
        .args(["--stdin", "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    x.stdin
        .take()
        .unwrap()
        .write_all("\u{feff}Имя \"A\" Z 00:00-01:00\r\nB +00:45 00:45-01:00\r\n".as_bytes())
        .unwrap();
    let result = x.wait_with_output().unwrap();
    assert!(result.status.success());
    let json = String::from_utf8(result.stdout).unwrap();
    assert!(json.contains(r#""name":"Имя \"A\"""#));
    assert!(json.contains(r#""minutes":15"#));
}
#[test]
fn errors_exit_nonzero_and_empty_result_is_valid() {
    let bad = cli().args(["--min", "0"]).output().unwrap();
    assert_eq!(bad.status.code(), Some(2));
    let good = cli()
        .args(["--json", "A Z 00:00-01:00", "B Z 01:00-02:00"])
        .output()
        .unwrap();
    assert!(good.status.success());
    assert!(String::from_utf8(good.stdout)
        .unwrap()
        .contains("\"windows\":[]"));
}
