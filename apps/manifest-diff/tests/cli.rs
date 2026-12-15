use std::io::Write;
use std::process::{Command, Output, Stdio};

fn cli(args: &[&str], data: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_manifest-diff"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Err(e) = child.stdin.take().unwrap().write_all(data.as_bytes()) {
        assert_eq!(e.kind(), std::io::ErrorKind::BrokenPipe);
    }
    child.wait_with_output().unwrap()
}

#[test]
fn cli_does_not_open_listed_paths() {
    // These are synthetic entries, not files that exist on the host.
    let out = cli(
        &["examples/before.sha256", "examples/after.sha256", "--json"],
        "",
    );
    assert_eq!(out.status.code(), Some(1));
    let s = String::from_utf8(out.stdout).unwrap();
    assert!(
        s.contains("\"unchanged\":1,\"changed\":1,\"removed\":1,\"added\":1,\"possible_moves\":1")
    );
    assert!(s.contains("\"from\":\"docs/old.txt\",\"to\":\"docs/readme.txt\""));
}

#[test]
fn equivalent_gnu_and_openssl_are_the_same() {
    let data = include_str!("../examples/before.sha256")
        .lines()
        .rev()
        .map(|line| {
            let (hex, path) = line.split_once("  ").unwrap();
            format!("SHA2-256({path})= {}\r\n", hex.to_uppercase())
        })
        .collect::<String>();
    let out = cli(&["examples/before.sha256", "-", "--json"], &data);
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8(out.stdout)
        .unwrap()
        .contains("\"equal\":true"));
}

#[test]
fn invalid_manifests_do_not_report_differences() {
    for s in ["", "xyz\n", "not-a-manifest\n"] {
        let out = cli(&["-", "examples/after.sha256", "--json"], s);
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        assert!(!out.stderr.is_empty());
    }
}

#[test]
fn cli_help_and_argument_errors() {
    assert_eq!(cli(&["--help"], "").status.code(), Some(0));
    assert_eq!(cli(&["--version"], "").status.code(), Some(0));
    assert_eq!(cli(&["-", "-"], "").status.code(), Some(2));
    assert_eq!(cli(&["--typo"], "").status.code(), Some(2));
}
