use std::process::Command;

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_print-grid"))
}

#[test]
fn emits_actual_size_a4_on_a_pipe() {
    let output = cli().output().unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("width=\"210mm\" height=\"297mm\""));
    assert!(text.contains("5 mm  ·  35 × 47 cells"));
    assert!(text.contains("h100.00000\""));
    assert!(text.contains("v100.00000\""));
    assert!(text.ends_with("</svg>\n"));
}

#[test]
fn unexpected_option_does_not_produce_an_svg() {
    let output = cli().args(["--ink", "red"]).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8(output.stderr).unwrap().contains("--ink"));
}

#[test]
fn does_not_overwrite_existing_files() {
    let temp = std::env::temp_dir().join(format!(
        "print-grid-out-{}-{}.svg",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let output = cli()
        .args(["--label", "Точки", "--dots", "--output"])
        .arg(&temp)
        .output()
        .unwrap();
    assert!(output.status.success());
    let bytes = std::fs::read(&temp).unwrap();
    let data = std::str::from_utf8(&bytes).unwrap();
    assert!(data.contains("Точки") && data.contains("<pattern"));
    let retry = cli().arg("--output").arg(&temp).output().unwrap();
    assert_eq!(retry.status.code(), Some(2));
    assert_eq!(std::fs::read(&temp).unwrap(), bytes);
    std::fs::remove_file(temp).unwrap();
}

#[test]
fn supports_corrected_dots_and_bilingual_help() {
    let output = cli()
        .args([
            "--paper",
            "legal",
            "--landscape",
            "--grid",
            "2,54",
            "--dots",
            "--measured-x",
            "99",
            "--measured-y",
            "101",
        ])
        .output()
        .unwrap();
    let s = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success());
    assert!(s.contains("width=\"355.6mm\" height=\"215.9mm\""));
    assert!(s.contains("h101.01010\"") && s.contains("v99.00990\""));
    for (flag, keyword) in [
        ("--help-ru", "Поля"),
        ("--help", "margin"),
        ("--version", "0.1.0"),
    ] {
        let o = cli().arg(flag).output().unwrap();
        assert!(o.status.success());
        assert!(String::from_utf8(o.stdout).unwrap().contains(keyword));
    }
}
