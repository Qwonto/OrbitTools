use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicU64, Ordering},
};
static SEQ: AtomicU64 = AtomicU64::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "orbit-assets-test-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Fixture(path)
    }
    fn run(&self, args: &[&str], stdin: &[u8]) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_markdown-assets"))
            .current_dir(&self.0)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(stdin).unwrap();
        child.wait_with_output().unwrap()
    }
    fn markdown(&self, input: &str) {
        fs::write(self.0.join("readme.md"), input).unwrap();
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[test]
fn report_real_samples_and_line_numbers() {
    let dir = Fixture::new();
    dir.markdown(include_str!("../samples/guide.md"));
    fs::write(
        dir.0.join("files.txt"),
        include_bytes!("../samples/files.txt"),
    )
    .unwrap();
    let out = dir.run(&["readme.md", "--files", "files.txt"], b"");
    assert_eq!(out.status.code(), Some(1));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("L4     CASE    media/Preview.png => media/preview.png"));
    assert!(text.contains("L5     MISSING media/front view.jpg"));
    assert!(text.contains("1 external"));
    dir.markdown(include_str!("../samples/clean.md"));
    let ok = dir.run(&["readme.md", "--files", "files.txt"], b"");
    assert!(ok.status.success());
    assert!(String::from_utf8(ok.stdout).unwrap().contains("3 exact"));
}
#[test]
fn check_against_index_instead_of_local_disk() {
    let dir = Fixture::new();
    dir.markdown("![not on disk](../media/a.png) <img src='lost.png'>");
    fs::write(dir.0.join("lost.png"), b"file on disk but not tracked").unwrap();
    let out = dir.run(
        &["readme.md", "--files", "-", "--base", "docs"],
        b"media/a.png\0docs/x.png\0",
    );
    assert_eq!(out.status.code(), Some(1));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("1 exact"));
    assert!(text.contains("MISSING docs/lost.png"));
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
}
#[test]
fn review_unsafe_and_unresolved_references() {
    let dir = Fixture::new();
    dir.markdown("![a](%2e%2e/private.png) ![thing][missing] ![c](file:///somewhere)");
    let out = dir.run(&["readme.md", "--files", "-"], b"");
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8(out.stdout)
        .unwrap()
        .contains("2 unsafe | 1 review"));
}
#[test]
fn invalid_index_and_limits_are_errors_not_clean() {
    let dir = Fixture::new();
    dir.markdown("![valid](logo.png)");
    for list in [&b"../outside.png"[..], &b"\xFF\xFE"[..]] {
        assert_eq!(
            dir.run(&["readme.md", "--files", "-"], list).status.code(),
            Some(2)
        );
    }
    fs::File::create(dir.0.join("huge.md"))
        .unwrap()
        .set_len(4 * 1024 * 1024 + 1)
        .unwrap();
    assert_eq!(
        dir.run(&["huge.md", "--files", "-"], b"").status.code(),
        Some(2)
    );
    assert_eq!(dir.run(&["readme.md"], b"").status.code(), Some(2));
}
#[test]
fn help_and_version_are_successful() {
    let dir = Fixture::new();
    for arg in ["--help", "-h", "--version"] {
        let out = dir.run(&[arg], b"");
        assert!(out.status.success());
        assert!(String::from_utf8(out.stdout)
            .unwrap()
            .contains("markdown-assets"));
    }
}
