use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

fn cmd() -> Command {
    Command::new(env!("CARGO_BIN_EXE_font-pair-check"))
}
fn short(table: &mut [u8], i: usize, n: u16) {
    table[i..i + 2].copy_from_slice(&n.to_be_bytes())
}
fn long(table: &mut [u8], i: usize, n: u32) {
    table[i..i + 4].copy_from_slice(&n.to_be_bytes())
}

// Build just enough sfnt table data to isolate cmap behavior. These are parser
// fixtures, not installable fonts. There is no borrowed artwork or real font.
fn fake_sfnt(entries: &[(char, u32)], format: u16) -> Vec<u8> {
    let mut head = vec![0; 54];
    short(&mut head, 18, 1024);
    let mut hhea = vec![0; 36];
    short(&mut hhea, 34, 1);
    let mut maxp = vec![0; 6];
    long(&mut maxp, 0, 0x5000);
    short(&mut maxp, 4, 8);
    let mut cmap = vec![0; 28 + 12 * entries.len()];
    short(&mut cmap, 2, 1);
    short(&mut cmap, 4, 3);
    short(&mut cmap, 6, 10);
    long(&mut cmap, 8, 12);
    short(&mut cmap, 12, format);
    long(&mut cmap, 16, 16 + 12 * entries.len() as u32);
    long(&mut cmap, 24, entries.len() as u32);
    for (i, &(cp, glyph)) in entries.iter().enumerate() {
        let pos = 28 + 12 * i;
        long(&mut cmap, pos, cp as u32);
        long(&mut cmap, pos + 4, cp as u32);
        long(&mut cmap, pos + 8, glyph);
    }
    let mut font = vec![0; 12 + 4 * 16];
    long(&mut font, 0, 0x10000);
    short(&mut font, 4, 4);
    for (i, (tag, table)) in [
        (b"cmap", cmap),
        (b"head", head),
        (b"hhea", hhea),
        (b"maxp", maxp),
    ]
    .into_iter()
    .enumerate()
    {
        let record = 12 + i * 16;
        let offset = font.len() as u32;
        font[record..record + 4].copy_from_slice(tag);
        long(&mut font, record + 8, offset);
        long(&mut font, record + 12, table.len() as u32);
        font.extend(table);
        while font.len() % 4 != 0 {
            font.push(0)
        }
    }
    font
}

struct Temp(PathBuf);
impl Temp {
    fn with(data: &[u8]) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "font-pair-{}-{}.ttf",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let mut f = std::fs::File::create_new(&path).unwrap();
        let temp = Self(path);
        f.write_all(data).unwrap();
        temp
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
fn check(text: &[u8], fonts: &[&Temp], opts: &[&str]) -> Output {
    let mut cmd = cmd();
    cmd.args(opts).arg("-");
    for font in fonts {
        cmd.arg(&font.0);
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Early argument failures can close stdin before the write.
    let _ = child.stdin.take().unwrap().write_all(text);
    child.wait_with_output().unwrap()
}

#[test]
fn finds_fallback_and_uncovered_character_from_files() {
    let a_data = fake_sfnt(&[('A', 1), ('B', 2)], 12);
    let a = Temp::with(&a_data);
    let b_data = fake_sfnt(&[('Б', 1), ('😁', 2)], 12);
    let b = Temp::with(&b_data);
    let out = check("ABББ\r\n😁X".as_bytes(), &[&a, &b], &["--json"]);
    let json = String::from_utf8(out.stdout).unwrap();
    assert_eq!(
        out.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        json.contains(r#""primary":2,"fallback":3,"missing":1,"review":0"#),
        "{json}"
    );
    assert!(json.contains(r#""code":"U+0058","status":"missing","count":1,"line":2,"column":2"#));
    assert!(json.contains(r#""code":"U+1F601","status":"fallback""#));
    assert_eq!(std::fs::read(&a.0).unwrap(), a_data);
    assert_eq!(std::fs::read(&b.0).unwrap(), b_data);
}
#[test]
fn passes_when_fallback_covers_all_remaining_code_points() {
    let a = Temp::with(&fake_sfnt(&[('Z', 1)], 12));
    let b = Temp::with(&fake_sfnt(&[('X', 1)], 12));
    let out = check(b"ZXZZ", &[&a, &b], &[]);
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8(out.stdout)
        .unwrap()
        .contains("Primary 3  /  Fallback 1"));
}
#[test]
fn notdef_and_out_of_range_are_not_real_coverage() {
    let a = Temp::with(&fake_sfnt(&[('A', 0), ('B', 9), ('C', 1)], 12));
    let out = check(b"ABC", &[&a], &["--json", "--limit", "1"]);
    assert_eq!(out.status.code(), Some(1));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains(r#""missing":2"#));
    assert!(text.contains(r#""omitted":1"#));
}
#[test]
fn rejects_last_resort_and_unreadable_font() {
    for bytes in [fake_sfnt(&[('Z', 2)], 13), b"broken".to_vec()] {
        let a = Temp::with(&bytes);
        let out = check(b"Z", &[&a], &[]);
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
    }
}
#[test]
fn unsupported_inputs_and_indices() {
    let a = Temp::with(&fake_sfnt(&[('Z', 1)], 12));
    for opts in [
        &["--fallback-index", "1"][..],
        &["--primary-index", "3"],
        &["--limit", "0"],
    ] {
        assert_eq!(check(b"Z", &[&a], opts).status.code(), Some(2))
    }
    for text in [&[0xff][..], &[][..], &[0][..]] {
        assert_eq!(check(text, &[&a], &[]).status.code(), Some(2))
    }
    assert_eq!(
        check("Z\u{fe0f}".as_bytes(), &[&a], &[]).status.code(),
        Some(1)
    );
}
#[test]
fn help_and_notices() {
    let out = cmd().arg("--help").output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8(out.stdout)
        .unwrap()
        .contains("PRIMARY.ttf"));
    let out = cmd().arg("--notices").output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8(out.stdout)
        .unwrap()
        .contains("Permission is hereby granted"));
}
