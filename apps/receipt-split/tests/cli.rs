use std::io::Write;
use std::process::{Command, Stdio};
fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_receipt-split"))
}
#[test]
fn balanced_weighted_order() {
    let result = cli()
        .args([
            "90.00",
            "Alex:2",
            "Bea",
            "Cam",
            "--tip",
            "10%",
            "--paid",
            "Alex=99.00",
        ])
        .output()
        .unwrap();
    assert!(result.status.success());
    let text = String::from_utf8(result.stdout).unwrap();
    assert!(text.contains("Bea → Alex  24.75"));
    assert!(text.contains("Cam → Alex  24.75"));
}
#[test]
fn split_input_rows_json() {
    let mut child = cli()
        .args(["--stdin", "--json", "--tip", "0.01"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all("\u{feff}# список\r\n1,00 Оля Сэм\r\n1.00 Сэм\r\n".as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    let text = String::from_utf8(result.stdout).unwrap();
    assert!(text.contains("\"total_cents\":201"));
    assert!(text.contains("\"name\":\"Сэм\",\"base_cents\":150,\"tip_cents\":1,\"due_cents\":151"));
    assert!(text.contains("\"transfers\":null"));
}
#[test]
fn payment_mismatch_does_not_emit_plan() {
    let out = cli()
        .args(["90", "Alex", "Bea", "--paid", "Alex=89.99"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8(out.stderr).unwrap().contains("89.99"));
}
