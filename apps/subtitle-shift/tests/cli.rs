use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};
static SEQ: AtomicU64 = AtomicU64::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "orbit-subtitle-test-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        fs::write(path.join("clip.srt"), include_bytes!("../samples/clip.srt")).unwrap();
        Fixture(path)
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_subtitle-shift"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn preview_then_create_then_refuse_existing() {
    let dir = Fixture::new();
    let preview = dir.run(&["clip.srt", "--shift", "-650"]);
    assert!(preview.status.success());
    assert!(String::from_utf8(preview.stdout)
        .unwrap()
        .contains("00:00:00,600"));
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    let args = ["clip.srt", "--output", "новый.srt", "--shift", "-650"];
    assert!(dir.run(&args).status.success());
    let saved = fs::read_to_string(dir.0.join("новый.srt")).unwrap();
    assert!(saved.contains("00:00:00,600 --> 00:00:02,350"));
    assert!(saved.contains("00:00:09,350 --> 00:00:11,850"));
    assert_eq!(dir.run(&args).status.code(), Some(2));
    assert_eq!(fs::read_to_string(dir.0.join("новый.srt")).unwrap(), saved);
    assert_eq!(
        dir.run(&["clip.srt", "--output", "clip.srt", "--shift", "1"])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(
        fs::read(dir.0.join("clip.srt")).unwrap(),
        include_bytes!("../samples/clip.srt")
    );
}
#[test]
fn negative_shift_and_bad_arguments_never_create_output() {
    let dir = Fixture::new();
    for args in [
        &["clip.srt", "--shift", "-2000", "--output", "no.srt"][..],
        &[
            "clip.srt", "--shift", "20", "--shift", "-1", "--output", "no.srt",
        ],
        &["clip.srt", "--sync", "10:10", "10:12", "--output", "no.srt"],
        &["clip.srt", "--shift", "0", "--output", "no.other"],
        &[
            "clip.srt",
            "--shift",
            "0",
            "--output",
            "clip.srt:stream.srt",
        ],
    ] {
        assert_eq!(dir.run(args).status.code(), Some(2));
    }
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
}
#[test]
fn two_point_resync_and_explicit_clipping() {
    let dir = Fixture::new();
    assert!(dir
        .run(&[
            "--sync",
            "1250:1500",
            "10000:11000",
            "clip.srt",
            "--output",
            "sync.srt"
        ])
        .status
        .success());
    let out = fs::read_to_string(dir.0.join("sync.srt")).unwrap();
    assert!(out.contains("00:00:01,500 -->"));
    assert!(out.contains("00:00:11,000 -->"));
    assert!(dir
        .run(&["clip.srt", "--shift", "-11000", "--clip", "--output", "cut.srt"])
        .status
        .success());
    assert!(fs::read_to_string(dir.0.join("cut.srt"))
        .unwrap()
        .replace("\r\n", "\n")
        .starts_with("2\n00:00:00,000 --> 00:00:01,500"));
}
#[test]
fn oversized_input_is_rejected() {
    let dir = Fixture::new();
    fs::File::create(dir.0.join("large.srt"))
        .unwrap()
        .set_len(16 * 1024 * 1024 + 1)
        .unwrap();
    let fail = dir.run(&["large.srt", "--shift", "0"]);
    assert_eq!(fail.status.code(), Some(2));
    assert!(String::from_utf8(fail.stderr).unwrap().contains("16 MiB"));
}
