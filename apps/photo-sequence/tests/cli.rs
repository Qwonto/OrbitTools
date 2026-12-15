use std::fs;
use std::io::Write;
use std::process::{Command, Output, Stdio};

fn cli(args: &[&str], data: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_photo-sequence"))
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
    for (name, code) in [("examples/card.txt", 1), ("examples/verified.txt", 0)] {
        let out = cli(&["--list", name, "--pairs", "--json"], "");
        assert_eq!(out.status.code(), Some(code));
        let s = String::from_utf8(out.stdout).unwrap();
        assert_eq!(s.contains("\"missing\":2"), code == 1);
        assert_eq!(s.contains("\"unpaired\":1"), code == 1);
        assert!(out.stderr.is_empty());
    }
}

#[test]
fn stdin_with_unicode_works() {
    let out = cli(
        &["--list", "-", "--range", "01..04", "--json"],
        "Фото01.jpeg\nФото02.jpg\n",
    );
    assert_eq!(out.status.code(), Some(1));
    let s = String::from_utf8(out.stdout).unwrap();
    assert!(s.contains("\"missing\":2"));
    assert!(s.contains("Фото"));
}

#[test]
fn invalid_inputs_not_false_passes() {
    for args in [
        vec!["--list", "-"],
        vec!["--list", "-", "--range", "8..2"],
        vec!["--list", "-", "--range"],
    ] {
        let out = cli(&args, "note.txt\n");
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        assert!(!out.stderr.is_empty());
    }
}

#[test]
fn directory_contents_unchanged_no_recursion() {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("photo-sequence-{}-{}", std::process::id(), stamp));
    fs::create_dir(&dir).unwrap();
    fs::create_dir(dir.join("nested")).unwrap();
    fs::write(dir.join("DSC001.JPG"), b"before").unwrap();
    fs::write(dir.join("nested/DSC002.JPG"), b"other").unwrap();
    fs::write(dir.join("DSC003.JPG"), b"after").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.join("nested/DSC002.JPG"), dir.join("DSC002.JPG")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_photo-sequence"))
        .arg(&dir)
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let s = String::from_utf8(out.stdout).unwrap();
    assert!(s.contains("\"missing\":1"));
    #[cfg(unix)]
    assert!(s.contains("\"skipped\":1"));
    assert_eq!(fs::read(dir.join("DSC001.JPG")).unwrap(), b"before");
    assert_eq!(fs::read(dir.join("nested/DSC002.JPG")).unwrap(), b"other");
    assert_eq!(fs::read(dir.join("DSC003.JPG")).unwrap(), b"after");
    #[cfg(unix)]
    fs::remove_file(dir.join("DSC002.JPG")).unwrap();
    for x in ["DSC001.JPG", "DSC003.JPG", "nested/DSC002.JPG"] {
        fs::remove_file(dir.join(x)).unwrap();
    }
    fs::remove_dir(dir.join("nested")).unwrap();
    fs::remove_dir(dir).unwrap();
}
