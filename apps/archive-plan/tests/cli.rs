use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
fn cmd() -> Command {
    Command::new(env!("CARGO_BIN_EXE_archive-plan"))
}
fn pipe(opts: &[&str], data: &[u8]) -> Output {
    let mut child = cmd()
        .args(opts)
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(data).unwrap();
    child.wait_with_output().unwrap()
}
fn word(buf: &mut [u8], i: usize, n: u16) {
    buf[i..i + 2].copy_from_slice(&n.to_le_bytes());
}
fn long(buf: &mut [u8], i: usize, n: u32) {
    buf[i..i + 4].copy_from_slice(&n.to_le_bytes());
}

// A small complete single-volume ZIP of empty files. No third-party fixtures.
fn archive(names: &[&str], utf8: bool) -> Vec<u8> {
    let mut data = Vec::new();
    let mut catalog = Vec::new();
    for name in names {
        let flags = if utf8 { 0x800 } else { 0 };
        let mut local = [0u8; 30];
        long(&mut local, 0, 0x04034b50);
        word(&mut local, 4, 20);
        word(&mut local, 6, flags);
        word(&mut local, 26, name.len() as u16);
        let mut central = [0u8; 46];
        long(&mut central, 0, 0x02014b50);
        word(&mut central, 4, 20);
        word(&mut central, 6, 20);
        word(&mut central, 8, flags);
        word(&mut central, 28, name.len() as u16);
        long(&mut central, 42, data.len() as u32);
        data.extend(local);
        data.extend(name.as_bytes());
        catalog.extend(central);
        catalog.extend(name.as_bytes());
    }
    let mut end = [0u8; 22];
    long(&mut end, 0, 0x06054b50);
    word(&mut end, 8, names.len() as u16);
    word(&mut end, 10, names.len() as u16);
    long(&mut end, 12, catalog.len() as u32);
    long(&mut end, 16, data.len() as u32);
    data.extend(catalog);
    data.extend(end);
    data
}
struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
fn zip_check(data: &[u8]) -> Output {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "archive-plan-test-{}-{}.zip",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut f = std::fs::File::create_new(&path).unwrap();
    let file = Temp(path);
    f.write_all(data).unwrap();
    drop(f);
    let result = cmd().arg("--json").arg(&file.0).output().unwrap();
    assert_eq!(std::fs::read(&file.0).unwrap(), data);
    result
}
#[test]
fn cli_manifest() {
    let out = cmd().arg("examples/clean.txt").output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("4 records  |  0 flags"));
    let out = cmd()
        .args(["--json", "--limit", "1", "examples/review.txt"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let s = String::from_utf8(out.stdout).unwrap();
    assert!(s.contains("\"records\":8,\"flags\":7"), "{s}");
    assert!(s.contains("\"omitted\":6"));
}
#[test]
fn pipe_utf8_nul_and_bidi() {
    let out = pipe(&["-0", "--json"], "a\0x\nu\u{202e}\0a\0".as_bytes());
    assert_eq!(out.status.code(), Some(1));
    let s = String::from_utf8(out.stdout).unwrap();
    assert!(s.contains("x\\u000au\\u202e"));
    assert!(s.contains("\"FILE_COLLISION\":1"));
    assert!(s.contains("\"other\":1"));
}
#[test]
fn input_errors() {
    for args in [
        vec!["--limit", "0"],
        vec!["--root", "relative"],
        vec!["--unknown"],
        vec!["--zip", "-"],
        vec!["--list", "-0", "-"],
    ] {
        assert_eq!(cmd().args(args).output().unwrap().status.code(), Some(2));
    }
    for bad in [&[][..], &[0xff][..]] {
        assert_eq!(pipe(&[], bad).status.code(), Some(2))
    }
    assert!(cmd().arg("--help").output().unwrap().status.success());
}
#[test]
fn zip_reads_names_only() {
    let valid = archive(&["Assets/", "Assets/Лого.svg"], true);
    assert_eq!(zip_check(&valid).status.code(), Some(0));
    let suspect = archive(&["a", "A", "../outside", "NUL.jpg"], false);
    let out = zip_check(&suspect);
    assert_eq!(out.status.code(), Some(1));
    let json = String::from_utf8(out.stdout).unwrap();
    for code in ["FILE_COLLISION", "DOT_SEGMENT", "RESERVED_DEVICE"] {
        assert!(json.contains(code));
    }
}
#[test]
fn bad_zip_is_not_clean() {
    assert_eq!(zip_check(b"tiny").status.code(), Some(2));
    assert_eq!(
        zip_check(&archive(&["Лого.svg"], false)).status.code(),
        Some(2)
    );
    let mut bytes = archive(&["a"], false);
    let end = bytes.len() - 22;
    long(&mut bytes, end + 16, 0xffffffff);
    assert_eq!(zip_check(&bytes).status.code(), Some(2));
    bytes.pop();
    assert_eq!(zip_check(&bytes).status.code(), Some(2));
}
