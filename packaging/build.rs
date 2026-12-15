mod art;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn ingest(dir: &Path, file: &str, out: &Path, slot: &str) -> String {
    let source = dir.join(file);
    println!("cargo:rerun-if-changed={}", source.display());
    let meta = fs::symlink_metadata(&source).expect("missing verified payload input");
    assert!(
        meta.is_file() && (1..=64 * 1024 * 1024).contains(&meta.len()),
        "unexpected payload size or type"
    );
    let bytes = fs::read(&source).unwrap();
    if slot == "program" {
        assert!(bytes.starts_with(b"MZ"), "not a Windows executable");
    }
    fs::write(out.join(slot), &bytes).unwrap();
    let hash = format!("{:x}", Sha256::digest(&bytes));
    format!(
        r#"Asset {{ name: {file:?}, bytes: include_bytes!(concat!(env!("OUT_DIR"), "/", {slot:?})), digest: {hash:?} }}"#
    )
}

fn main() {
    println!("cargo:rerun-if-changed=art.rs");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/installer.manifest");
    println!("cargo:rerun-if-changed=assets/apps.tsv");
    println!("cargo:rerun-if-env-changed=ORBIT_TOOL");
    println!("cargo:rerun-if-env-changed=ORBIT_INPUTS");
    let key = env::var("ORBIT_TOOL").expect("Use python3 tools/build.py");
    let dir = PathBuf::from(env::var_os("ORBIT_INPUTS").expect("Use python3 tools/build.py"));
    let (index, row) = include_str!("assets/apps.tsv")
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .enumerate()
        .find(|(_, l)| l.split('\t').next() == Some(&key))
        .expect("unknown product");
    let fields = row.split('\t').collect::<Vec<_>>();
    let [slug, title, version, accent, intro] = fields.as_slice() else {
        panic!("Invalid catalog")
    };
    assert!(slug
        .bytes()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'));
    assert!(title
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || c == b' '));
    let parts = version
        .split('.')
        .map(|s| s.parse::<u16>().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(parts.len(), 3);
    let tuple = format!("{},{},{},0", parts[0], parts[1], parts[2]);
    assert_eq!(accent.len(), 6);
    let color: [u8; 3] =
        std::array::from_fn(|i| u8::from_str_radix(&accent[i * 2..i * 2 + 2], 16).unwrap());
    let app_id = format!("OrbitTools-{slug}");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let exe = ingest(&dir, &format!("{slug}.exe"), &out, "program");
    let guide = ingest(&dir, "START.txt", &out, "guide");
    let notice = ingest(&dir, "THIRD_PARTY.txt", &out, "notices");
    let source = format!(
        r#"pub static PRODUCT: Product = Product {{
        id:{app_id:?}, name:{title:?}, version:{version:?}, color:{color:?},
        intro:{intro:?}, note:"Запуск через терминал. Переменная PATH не меняется. Инструкция: START.txt.",
        assets:&[{exe},{guide},{notice}],
    }};"#
    );
    fs::write(out.join("product.rs"), source).unwrap();
    let front = art::render(index, color, art::W, art::H, 550., 87., 1.);
    fs::write(out.join("front.raw"), &front).unwrap();
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let ico = out.join("tool.ico");
    fs::write(&ico, art::icon(index, color)).unwrap();
    let stem = slug
        .split('-')
        .map(|s| s[..1].to_uppercase() + &s[1..])
        .collect::<String>();
    let filename = format!("Orbit{stem}-{version}-Setup.exe");
    let path = |p: PathBuf| {
        fs::canonicalize(p)
            .unwrap()
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .replace('\\', "/")
    };
    let manifest = path(PathBuf::from("assets/installer.manifest"));
    let icon = path(ico);
    let rc = out.join("setup.rc");
    fs::write(
        &rc,
        format!(
            r#"
1 ICON "{icon}"
1 24 "{manifest}"
1 VERSIONINFO
FILEVERSION {tuple}
PRODUCTVERSION {tuple}
FILEFLAGSMASK 0x3fL
FILEFLAGS 0
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
   BLOCK "040904B0"
   BEGIN
    VALUE "CompanyName", "Qwan\0"
    VALUE "FileDescription", "{title} Setup\0"
    VALUE "FileVersion", "{version}\0"
    VALUE "OriginalFilename", "{filename}\0"
    VALUE "ProductName", "{title}\0"
    VALUE "ProductVersion", "{version}\0"
   END
  END
  BLOCK "VarFileInfo"
  BEGIN
   VALUE "Translation", 0x0409, 1200
  END
END
"#
        ),
    )
    .unwrap();
    let object = out.join("setup.res.o");
    let mut c =
        Command::new(env::var_os("WINDRES").unwrap_or_else(|| "x86_64-w64-mingw32-windres".into()));
    if let Some(cc) = env::var_os("CC_x86_64_pc_windows_gnu")
        .or_else(|| env::var_os("CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER"))
    {
        c.arg("--preprocessor").arg(cc).args([
            "--preprocessor-arg=-E",
            "--preprocessor-arg=-xc",
            "--preprocessor-arg=-DRC_INVOKED",
        ]);
    }
    assert!(c
        .args(["-O", "coff"])
        .arg(&rc)
        .arg(&object)
        .status()
        .unwrap()
        .success());
    println!("cargo:rustc-link-arg={}", object.display());
}
