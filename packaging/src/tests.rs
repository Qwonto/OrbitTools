use crate::{
    core::{Install, State},
    products::PRODUCT,
};
use std::fs;
use std::path::{Path, PathBuf};
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("test-{:016x}", getrandom::u64().unwrap()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn plan(&self) -> Install<'static> {
        Install {
            app: &PRODUCT,
            base: self.0.clone(),
        }
    }
    fn desktop(&self) -> PathBuf {
        let d = self.0.join("Desktop");
        fs::create_dir(&d).unwrap();
        d
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn link(_: &Path, out: &Path) -> std::io::Result<()> {
    fs::write(out, b"synthetic link for tests only")
}
#[test]
fn embedded_release_matches_pinned_hashes() {
    PRODUCT.validate().unwrap();
    assert!(PRODUCT.assets[0].bytes.starts_with(b"MZ"));
    assert!(PRODUCT.size() > 1024);
    assert!(PRODUCT.assets.len() >= 3);
    assert!(PRODUCT.name.len() <= 22);
    assert!(!PRODUCT.intro.is_empty() && !PRODUCT.note.is_empty());
    assert!(PRODUCT.color.iter().any(|c| *c > 165));
    let hero = include_bytes!(concat!(env!("OUT_DIR"), "/front.raw"));
    assert_eq!(hero.len(), 680 * 182 * 4);
}
#[test]
fn first_install_then_repeat_then_uninstall() {
    let t = Temp::new();
    let i = t.plan();
    let settings = t.0.join(PRODUCT.id);
    fs::create_dir(&settings).unwrap();
    let prefs = settings.join("settings.json");
    fs::write(&prefs, "keep").unwrap();
    assert_eq!(i.state().unwrap(), State::New);
    i.install().unwrap();
    i.install().unwrap();
    assert_eq!(i.state().unwrap(), State::Ready);
    for a in PRODUCT.assets {
        assert_eq!(fs::read(i.root().join(a.name)).unwrap(), a.bytes);
    }
    assert_eq!(i.root().parent().unwrap(), t.0.join("Programs"));
    i.uninstall(None).unwrap();
    assert_eq!(i.state().unwrap(), State::New);
    assert!(!i.root().exists());
    assert_eq!(fs::read_to_string(prefs).unwrap(), "keep");
}
#[test]
fn occupied_folder_is_not_owned() {
    let t = Temp::new();
    let i = t.plan();
    fs::create_dir_all(i.root()).unwrap();
    fs::write(i.executable(), "preexisting").unwrap();
    assert!(i.install().is_err());
    assert!(i.uninstall(None).is_err());
    assert_eq!(fs::read(i.executable()).unwrap(), b"preexisting");
}
#[test]
fn reject_modified_payload_on_launch_uninstall_or_reinstall() {
    let t = Temp::new();
    let i = t.plan();
    i.install().unwrap();
    fs::write(i.executable(), "tampered").unwrap();
    assert!(i.check_not_in_use().is_err());
    assert!(i.install().is_err());
    assert!(i.uninstall(None).is_err());
    assert_eq!(fs::read(i.executable()).unwrap(), b"tampered");
}
#[test]
fn never_recurse_into_unknown_files() {
    let t = Temp::new();
    let i = t.plan();
    i.install().unwrap();
    let extra = i.root().join("notes");
    fs::create_dir(&extra).unwrap();
    fs::write(extra.join("work"), "abc").unwrap();
    assert!(i.uninstall(None).is_err());
    assert!(i.install().is_err());
    assert_eq!(fs::read(extra.join("work")).unwrap(), b"abc");
}
#[test]
fn shortcut_explicit_idempotent_and_removed_only_if_owned() {
    let t = Temp::new();
    let i = t.plan();
    let d = t.desktop();
    i.install().unwrap();
    let target = i.shortcut_path(&d);
    assert!(!target.exists());
    i.add_shortcut(&d, link).unwrap();
    i.add_shortcut(&d, |_, _| panic!("must not replace"))
        .unwrap();
    assert!(target.exists());
    i.uninstall(Some(&d)).unwrap();
    assert!(!target.exists());
}
#[test]
fn edited_shortcut_survives_uninstall() {
    let t = Temp::new();
    let i = t.plan();
    let d = t.desktop();
    i.install().unwrap();
    i.add_shortcut(&d, link).unwrap();
    let target = i.shortcut_path(&d);
    fs::write(&target, "edited").unwrap();
    assert!(i.add_shortcut(&d, link).is_err());
    i.uninstall(Some(&d)).unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"edited");
}
#[test]
fn shortcut_creation_error_does_not_break_program() {
    let t = Temp::new();
    let i = t.plan();
    let d = t.desktop();
    i.install().unwrap();
    assert!(i
        .add_shortcut(&d, |_, _| Err(std::io::Error::other("test")))
        .is_err());
    assert!(!i.shortcut_path(&d).exists());
    assert_eq!(i.state().unwrap(), State::Ready);
}
#[test]
fn existing_foreign_link_is_preserved() {
    let t = Temp::new();
    let i = t.plan();
    let d = t.desktop();
    i.install().unwrap();
    let target = i.shortcut_path(&d);
    fs::write(&target, "other").unwrap();
    assert!(i.add_shortcut(&d, link).is_err());
    i.uninstall(Some(&d)).unwrap();
    assert_eq!(fs::read(target).unwrap(), b"other");
}
#[test]
fn bad_receipt_is_not_an_update() {
    let t = Temp::new();
    let i = t.plan();
    i.install().unwrap();
    fs::write(i.root().join(".orbit-install-v1"), "another product").unwrap();
    assert!(i.install().is_err());
    assert!(i.uninstall(None).is_err());
    assert!(i.executable().is_file());
}
#[cfg(unix)]
#[test]
fn no_follow_any_ancestor_or_link_in_programs() {
    use std::os::unix::fs::symlink;
    let t = Temp::new();
    let i = t.plan();
    let unrelated = t.0.join("unrelated");
    fs::create_dir(&unrelated).unwrap();
    symlink(&unrelated, t.0.join("Programs")).unwrap();
    assert!(i.install().is_err());
    assert!(i.uninstall(None).is_err());
    assert!(fs::read_dir(&unrelated).unwrap().next().is_none());
    fs::remove_file(t.0.join("Programs")).unwrap();
    fs::create_dir(t.0.join("Programs")).unwrap();
    symlink(&unrelated, i.root()).unwrap();
    assert!(i.install().is_err());
    assert!(i.uninstall(None).is_err());
    fs::remove_file(i.root()).unwrap();
    i.install().unwrap();
    let real = unrelated.join("real.exe");
    fs::rename(i.executable(), &real).unwrap();
    symlink(&real, i.executable()).unwrap();
    assert!(i.uninstall(None).is_err());
    assert!(i.install().is_err());
    assert!(real.exists());
}
#[test]
fn reject_path_traversal_in_base() {
    let t = Temp::new();
    let mut i = t.plan();
    i.base.push("..");
    assert!(i.install().is_err());
    i.base = PathBuf::from("relative/dir");
    assert!(i.install().is_err());
}

#[test]
fn desktop_shortcut_opens_the_folder_not_a_console_that_immediately_closes() {
    let t = Temp::new();
    let i = t.plan();
    let desktop = t.desktop();
    i.install().unwrap();
    i.add_shortcut(&desktop, |path, link_path| {
        assert_eq!(path, i.root());
        link(path, link_path)
    })
    .unwrap();
    i.uninstall(Some(&desktop)).unwrap();
}

#[test]
fn preserve_modified_guide_instead_of_deleting_its_notes() {
    let t = Temp::new();
    let i = t.plan();
    i.install().unwrap();
    let path = i.root().join("START.txt");
    fs::write(&path, "custom directions").unwrap();
    assert!(i.uninstall(None).is_err());
    assert_eq!(fs::read(path).unwrap(), b"custom directions");
}
