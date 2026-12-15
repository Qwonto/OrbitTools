use std::io::Write;
use std::process::{Command, Output, Stdio};
fn cli(args: &[&str], data: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_csv-contract"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Err(e) = child.stdin.take().unwrap().write_all(data.as_bytes()) {
        // Invalid arguments can cause the child to exit before reading stdin.
        assert_eq!(e.kind(), std::io::ErrorKind::BrokenPipe);
    }
    child.wait_with_output().unwrap()
}

#[test]
fn dirty_and_clean_files() {
    for (name, code) in [("examples/export.csv", 1), ("examples/verified.csv", 0)] {
        let out = cli(
            &[
                name,
                "--against",
                "examples/contract.csv",
                "--key",
                "id",
                "--required",
                "region",
                "--json",
            ],
            "",
        );
        assert_eq!(out.status.code(), Some(code));
        let s = String::from_utf8(out.stdout).unwrap();
        assert_eq!(s.contains("\"findings\":3"), code == 1);
        assert!(s.contains("\"rows\":4"));
        assert!(!s.contains("A01"));
        assert!(out.stderr.is_empty());
    }
}

#[test]
fn stdin_with_unicode_works() {
    let out = cli(
        &["-", "--required", "Имя", "--json"],
        "\u{feff}Номер;Имя\r\n1;Иван\r\n",
    );
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8(out.stdout)
        .unwrap()
        .contains("\"delimiter\":\"semicolon\""));
}

#[test]
fn malformed_data_and_invalid_args_do_not_pass() {
    for args in [
        vec!["-"],
        vec!["-", "--against", "-"],
        vec!["-", "--key"],
        vec!["-", "--any-order"],
    ] {
        let out = cli(&args, "a,b\n1,\"bad");
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        assert!(!out.stderr.is_empty());
    }
}
