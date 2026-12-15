use std::io::Write;
use std::process::{Command, Stdio};
fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_chapter-clock"))
}
#[test]
fn valid_pasteable_marks() {
    let out = cli()
        .args(["59:59 Intro", "00:10 Body", "00:10 End"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "00:00 Intro\n59:59 Body\n01:00:09 End\n"
    );
}
#[test]
fn last_chapter_is_checked() {
    let out = cli()
        .args([
            "--starts", "--total", "00:29", "00:00 A", "00:10 B", "00:20 C",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8(out.stderr).unwrap().contains("9 с"));
}
#[test]
fn pipe_utf8_crlf_and_comments() {
    let mut p = cli()
        .args(["--stdin", "--total", "00:30"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    p.stdin
        .take()
        .unwrap()
        .write_all("\u{feff}# список\r\n0:10 А\r\n0:10 Б\r\n0:10 В\r\n".as_bytes())
        .unwrap();
    let out = p.wait_with_output().unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "00:00 А\n00:10 Б\n00:20 В\n"
    );
}
#[test]
fn metadata_never_merges_an_escaped_trailing_slash_with_next_section() {
    let bad = cli()
        .args(["--ffmetadata", "0:10 A\\", "0:10 B", "0:10 C"])
        .output()
        .unwrap();
    assert_eq!(bad.status.code(), Some(2));
    assert!(bad.stdout.is_empty());
    let plain = cli()
        .args(["0:10 A\\", "0:10 B", "0:10 C"])
        .output()
        .unwrap();
    assert!(plain.status.success());
}
