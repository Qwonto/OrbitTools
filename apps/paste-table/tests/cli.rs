use std::io::Write;
use std::process::{Command, Output, Stdio};

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_paste-table"))
}

fn pipe(args: &[&str], data: &[u8]) -> Output {
    let mut child = cli()
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(data).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn accepts_utf8_piped_tsv_and_protects_markup() {
    let s = "Код\tРасход\tТекст\r\n0005\t-2,2\t\"A|B\"\r\n0079\t0\t<img src=x>";
    let p = pipe(&[], s.as_bytes());
    assert!(p.status.success());
    assert!(p.stderr.is_empty());
    assert_eq!(String::from_utf8(p.stdout).unwrap(),
        "| Код | Расход | Текст |\n| --- | ---: | --- |\n| 0005 | -2,2 | A&#124;B |\n| 0079 | 0 | &lt;img src=x&gt; |\n");
}

#[test]
fn supports_reordered_flags_and_all_input_modes() {
    let p = pipe(
        &[
            "--delimiter",
            "comma",
            "-",
            "--align",
            "c,a",
            "--no-header",
            "--lang",
            "ru",
        ],
        b"\"x,y\",-123\n",
    );
    assert_eq!(
        String::from_utf8(p.stdout).unwrap(),
        "| Столбец 1 | Столбец 2 |\n| :---: | ---: |\n| x,y | -123 |\n"
    );
    let p = pipe(
        &["--literal", "--delimiter", "pipe"],
        b"name|word\nDan|2\" panel",
    );
    assert!(String::from_utf8(p.stdout)
        .unwrap()
        .contains("| Dan | 2\" panel |"));
}

#[test]
fn error_never_leaves_a_partial_table_on_stdout() {
    for s in [
        &b"col1\tcol2\nx"[..],
        b"\xff\xfe\x00",
        b"a\tb\n\"wrong",
        b"",
        b"\0",
        b"h\nok\n\x1b[0m",
    ] {
        let o = pipe(&[], s);
        assert!(o.stdout.is_empty());
        assert_eq!(o.status.code(), Some(2));
        assert!(!o.stderr.is_empty());
    }
    let long = vec![b'a'; 2 * 1024 * 1024 + 1];
    let o = pipe(&[], &long);
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8(o.stderr).unwrap().contains("2 MiB"));
}

#[test]
fn explicit_files_are_not_replaced_or_created_on_parse_errors() {
    let path = std::env::temp_dir().join(format!(
        "paste-table-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&path).unwrap();
    let input = path.join("input.csv");
    let out = path.join("отчёт.md");
    let output = || {
        cli()
            .arg(&input)
            .args(["--delimiter", "semicolon", "--output"])
            .arg(&out)
            .output()
            .unwrap()
    };
    std::fs::write(&input, b"A;B\nx\n").unwrap();
    assert_eq!(output().status.code(), Some(2));
    assert!(!out.exists());
    let source = "A;B\r\nx;4\r\n";
    std::fs::write(&input, source).unwrap();
    assert!(output().status.success());
    let result = std::fs::read_to_string(&out).unwrap();
    assert_eq!(result, "| A | B |\n| --- | ---: |\n| x | 4 |\n");
    assert_eq!(output().status.code(), Some(2));
    assert_eq!(std::fs::read_to_string(&out).unwrap(), result);
    assert_eq!(std::fs::read_to_string(&input).unwrap(), source);
    std::fs::remove_file(input).unwrap();
    std::fs::remove_file(out).unwrap();
    std::fs::remove_dir(path).unwrap();
}

#[test]
fn flags_validate_before_reading_input() {
    for a in [
        &["--lang", "zz"][..],
        &["--delimiter", "auto"],
        &["--output", "test.doc"],
        &["--literal", "--literal"],
        &["--unknown"],
        &["file1", "file2"],
        &["--align"],
        &["--align", "upside-down"],
    ] {
        assert_eq!(cli().args(a).output().unwrap().status.code(), Some(2));
    }
    for (flag, word) in [
        ("--help", "UTF-8"),
        ("--help-ru", "Разделитель"),
        ("--version", "0.1.0"),
    ] {
        let p = cli().arg(flag).output().unwrap();
        assert!(p.status.success());
        assert!(String::from_utf8(p.stdout).unwrap().contains(word));
    }
}
