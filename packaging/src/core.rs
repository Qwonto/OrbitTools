//! Installer transactions are limited to a fixed allow-list. No user input is
//! interpreted as a filesystem path. Data/settings directory is never a target.
use sha2::{Digest, Sha256};
use std::fs::{self, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Component, Path, PathBuf};

const RECEIPT: &str = ".orbit-install-v1";
const SHORTCUT_RECEIPT: &str = ".orbit-shortcut-v1";
const MAX_LINK_SIZE: u64 = 256 * 1024;

#[derive(Clone, Copy)]
pub struct Asset {
    pub name: &'static str,
    pub bytes: &'static [u8],
    pub digest: &'static str,
}

pub struct Product {
    pub id: &'static str,
    pub name: &'static str,
    pub version: &'static str,
    pub color: [u8; 3],
    pub intro: &'static str,
    pub note: &'static str,
    pub assets: &'static [Asset],
}

fn fail(msg: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, msg.to_owned())
}
fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn leaf(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && !s.ends_with(['.', ' '])
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_. ".contains(&c))
        && !matches!(
            s.split('.')
                .next()
                .unwrap_or("")
                .to_ascii_uppercase()
                .as_str(),
            "NUL"
                | "CON"
                | "PRN"
                | "AUX"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        )
}

impl Product {
    pub fn validate(&self) -> io::Result<()> {
        if !leaf(self.id)
            || !leaf(self.name)
            || !leaf(self.version)
            || self.assets.is_empty()
            || !self.assets[0].name.ends_with(".exe")
        {
            return Err(fail("Некорректное имя приложения."));
        }
        for (i, a) in self.assets.iter().enumerate() {
            if !leaf(a.name)
                || a.name.starts_with('.')
                || self.assets[..i]
                    .iter()
                    .any(|b| b.name.eq_ignore_ascii_case(a.name))
                || a.bytes.is_empty()
                || hash(a.bytes) != a.digest
            {
                return Err(fail("Файлы установщика повреждены. Скачайте его заново."));
            }
        }
        Ok(())
    }
    fn receipt(&self) -> String {
        let mut s = format!("Qwan.Install/1\n{}\n{}\n", self.id, self.version);
        for f in self.assets {
            s.push_str(&format!("{}  {}\n", f.digest, f.name))
        }
        s
    }
    pub fn size(&self) -> usize {
        self.assets.iter().map(|a| a.bytes.len()).sum()
    }
}

pub fn check_root(dir: &Path) -> io::Result<()> {
    if !dir.is_absolute()
        || dir
            .components()
            .any(|c| matches!(c, Component::CurDir | Component::ParentDir))
    {
        return Err(fail("Неверный путь к локальному профилю."));
    }
    #[cfg(windows)]
    {
        use std::path::Prefix;
        if !matches!(dir.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)))
        {
            return Err(fail(
                "Сетевые и специальные пути установки не поддерживаются.",
            ));
        }
    }
    for p in dir.ancestors() {
        let m = fs::symlink_metadata(p)?;
        if !m.is_dir() || redirect(&m) {
            return Err(fail(
                "Папка перенаправлена. Выберите локальный профиль без ссылок.",
            ));
        }
    }
    Ok(())
}

#[cfg(windows)]
fn redirect(m: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    m.file_attributes() & 0x400 != 0
}
#[cfg(not(windows))]
fn redirect(m: &Metadata) -> bool {
    m.file_type().is_symlink()
}

fn regular(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let m = fs::symlink_metadata(path)?;
    if !m.is_file() || redirect(&m) || m.len() > limit {
        return Err(fail(
            "В папке обнаружен посторонний, изменённый или перенаправленный файл.",
        ));
    }
    let mut f = OpenOptions::new();
    f.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT: re-check the handle, not just the preceding stat.
        f.custom_flags(0x0020_0000);
    }
    let file = f.open(path)?;
    let m = file.metadata()?;
    if !m.is_file() || redirect(&m) || m.len() > limit {
        return Err(fail("Неверный формат локального файла."));
    }
    let mut buf = Vec::with_capacity(m.len() as usize);
    file.take(limit + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 > limit {
        return Err(fail("Некорректный размер файла."));
    }
    Ok(buf)
}

fn absent(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(false),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e),
    }
}

fn create_only(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut f = OpenOptions::new().write(true).create_new(true).open(path)?;
    if let Err(e) = f.write_all(data).and_then(|_| f.sync_all()) {
        drop(f);
        let _ = fs::remove_file(path);
        return Err(e);
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    New,
    Ready,
}

pub struct Install<'a> {
    pub app: &'a Product,
    pub base: PathBuf,
}
impl<'a> Install<'a> {
    pub fn root(&self) -> PathBuf {
        self.base.join("Programs").join(self.app.id)
    }
    #[cfg(test)]
    pub fn executable(&self) -> PathBuf {
        self.root().join(self.app.assets[0].name)
    }
    fn marker(&self, path: &Path) -> io::Result<()> {
        let expected = self.app.receipt();
        if regular(&path.join(RECEIPT), expected.len() as u64)? != expected.as_bytes() {
            return Err(fail(
                "Другая версия установки. Сначала удалите её через соответствующий установщик.",
            ));
        }
        Ok(())
    }
    fn inspect(&self, dir: &Path) -> io::Result<()> {
        check_root(dir)?;
        if absent(&dir.join(RECEIPT))? {
            return Err(fail("Папка уже занята. Чужие файлы не изменены."));
        }
        self.marker(dir)?;
        for entry in fs::read_dir(dir)? {
            let item = entry?;
            let n = item.file_name();
            let n = n
                .to_str()
                .ok_or_else(|| fail("Неизвестный файл в папке."))?;
            if n == SHORTCUT_RECEIPT {
                let b = regular(&item.path(), 64)?;
                if b.len() != 64 || !b.iter().all(u8::is_ascii_hexdigit) {
                    return Err(fail("Некорректная запись ярлыка."));
                }
            } else if n != RECEIPT && !self.app.assets.iter().any(|a| a.name == n) {
                return Err(fail(
                    "Есть дополнительные файлы. Уберите их из папки приложения и повторите.",
                ));
            }
        }
        for f in self.app.assets {
            let installed = regular(&dir.join(f.name), f.bytes.len() as u64)?;
            if hash(&installed) != f.digest {
                return Err(fail(
                    "Программа была изменена. Установщик не заменит эти файлы.",
                ));
            }
        }
        Ok(())
    }
    pub fn state(&self) -> io::Result<State> {
        self.app.validate()?;
        check_root(&self.base)?;
        let parent = self.base.join("Programs");
        if absent(&parent)? {
            return Ok(State::New);
        }
        check_root(&parent)?;
        let dest = self.root();
        if absent(&dest)? {
            return Ok(State::New);
        }
        self.inspect(&dest)?;
        Ok(State::Ready)
    }

    fn scratch(&self, kind: &str) -> io::Result<PathBuf> {
        let parent = self.base.join("Programs");
        check_root(&parent)?;
        let seed =
            getrandom::u64().map_err(|_| io::Error::other("Не удалось выбрать временное имя."))?;
        for ix in 0..32 {
            let path = parent.join(format!(".{}-{}-{:016x}-{}", self.app.id, kind, seed, ix));
            match fs::create_dir(&path) {
                Ok(()) => {
                    check_root(&path)?;
                    return Ok(path);
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(fail("Не удалось создать временную папку."))
    }

    fn discard_stage(&self, dir: &Path) {
        if check_root(dir).is_err() {
            return;
        }
        for n in self.app.assets.iter().map(|a| a.name).chain([RECEIPT]) {
            let _ = fs::remove_file(dir.join(n));
        }
        let _ = fs::remove_dir(dir);
    }

    pub fn install(&self) -> io::Result<()> {
        if self.state()? == State::Ready {
            return Ok(());
        }
        let parent = self.base.join("Programs");
        if absent(&parent)? {
            fs::create_dir(&parent)?
        }
        check_root(&parent)?;
        let stage = self.scratch("install")?;
        let result = (|| {
            for a in self.app.assets {
                create_only(&stage.join(a.name), a.bytes)?;
            }
            create_only(&stage.join(RECEIPT), self.app.receipt().as_bytes())?;
            self.inspect(&stage)?;
            check_root(&parent)?;
            if !absent(&self.root())? {
                return Err(fail("Папка установки уже занята."));
            }
            fs::rename(&stage, self.root())
        })();
        if result.is_err() {
            self.discard_stage(&stage);
        }
        result?;
        self.inspect(&self.root())
    }

    pub fn shortcut_path(&self, desktop: &Path) -> PathBuf {
        desktop.join(format!("{}.lnk", self.app.name))
    }

    pub fn add_shortcut(
        &self,
        desktop: &Path,
        make: impl FnOnce(&Path, &Path) -> io::Result<()>,
    ) -> io::Result<()> {
        self.inspect(&self.root())?;
        check_root(desktop)?;
        let receipt = self.root().join(SHORTCUT_RECEIPT);
        let final_path = self.shortcut_path(desktop);
        if !absent(&final_path)? {
            if self.matches_shortcut(desktop)? {
                return Ok(());
            }
            return Err(fail("Ярлык с таким именем уже есть. Он не был заменён."));
        }
        let stage = self.scratch("desktop")?;
        let link = stage.join("target.lnk");
        let result = (|| {
            make(&self.root(), &link)?;
            let bytes = regular(&link, MAX_LINK_SIZE)?;
            if bytes.is_empty() {
                return Err(fail("Не удалось сформировать ярлык."));
            }
            check_root(desktop)?;
            create_only(&final_path, &bytes)?;
            let digest = hash(&bytes);
            let record = (|| {
                if !absent(&receipt)? {
                    fs::remove_file(&receipt)?;
                }
                create_only(&receipt, digest.as_bytes())
            })();
            if let Err(e) = record {
                if check_root(desktop).is_ok()
                    && regular(&final_path, MAX_LINK_SIZE).is_ok_and(|b| b == bytes)
                {
                    let _ = fs::remove_file(&final_path);
                }
                return Err(e);
            }
            Ok(())
        })();
        if check_root(&stage).is_ok() {
            let _ = fs::remove_file(&link);
            let _ = fs::remove_dir(&stage);
        }
        result
    }

    fn matches_shortcut(&self, desktop: &Path) -> io::Result<bool> {
        check_root(desktop)?;
        let record = self.root().join(SHORTCUT_RECEIPT);
        if absent(&record)? {
            return Ok(false);
        }
        let shortcut = self.shortcut_path(desktop);
        if absent(&shortcut)? {
            return Ok(false);
        }
        Ok(regular(&record, 64)? == hash(&regular(&shortcut, MAX_LINK_SIZE)?).as_bytes())
    }

    pub fn uninstall(&self, desktop: Option<&Path>) -> io::Result<()> {
        if self.state()? != State::Ready {
            return Err(fail("Приложение не установлено."));
        }
        self.check_not_in_use()?;
        let root = self.root();
        let marker = root.join(SHORTCUT_RECEIPT);
        let link_digest = if absent(&marker)? {
            None
        } else {
            Some(regular(&marker, 64)?)
        };
        let own_link = desktop
            .filter(|dir| self.matches_shortcut(dir).unwrap_or(false))
            .map(|d| self.shortcut_path(d));
        let stage = self.scratch("remove")?;
        let backup = stage.join("owned");
        if let Err(e) = fs::rename(&root, &backup) {
            let _ = fs::remove_dir(&stage);
            return Err(e);
        }
        if let Err(e) = self.inspect(&backup) {
            let _ = fs::rename(&backup, &root);
            let _ = fs::remove_dir(&stage);
            return Err(e);
        }
        // Destructive commands are confined to the fixed, verified payload set.
        // Never recurse, even into an app-owned location.
        let result = (|| {
            for a in self.app.assets {
                fs::remove_file(backup.join(a.name))?;
            }
            if !absent(&backup.join(SHORTCUT_RECEIPT))? {
                fs::remove_file(backup.join(SHORTCUT_RECEIPT))?;
            }
            fs::remove_file(backup.join(RECEIPT))?;
            fs::remove_dir(&backup)?;
            Ok::<_, io::Error>(())
        })();
        if let Err(e) = result {
            if check_root(&backup).is_ok() {
                for a in self.app.assets {
                    if absent(&backup.join(a.name)).unwrap_or(false) {
                        let _ = create_only(&backup.join(a.name), a.bytes);
                    }
                }
                let _ = create_only(&backup.join(RECEIPT), self.app.receipt().as_bytes());
                if let Some(record) = link_digest.as_ref() {
                    let _ = create_only(&backup.join(SHORTCUT_RECEIPT), record);
                }
                let _ = fs::rename(&backup, &root);
                let _ = fs::remove_dir(&stage);
            }
            return Err(e);
        }
        let _ = fs::remove_dir(&stage);
        if let (Some(path), Some(wanted)) = (own_link, link_digest) {
            if check_root(path.parent().unwrap()).is_ok()
                && regular(&path, MAX_LINK_SIZE).is_ok_and(|b| hash(&b).as_bytes() == wanted)
            {
                let _ = fs::remove_file(&path);
            }
        }
        Ok(())
    }

    pub fn check_not_in_use(&self) -> io::Result<()> {
        self.inspect(&self.root())?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            for a in self.app.assets {
                if a.name.ends_with(".exe") || a.name.ends_with(".dll") {
                    let _f = OpenOptions::new()
                        .read(true)
                        .write(true)
                        .share_mode(0)
                        .open(self.root().join(a.name))
                        .map_err(|_| fail("Закройте утилиту в терминале и повторите."))?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_are_leaves_not_paths() {
        for n in [
            "NUL",
            "..",
            "..\\app",
            "../app",
            "a:b",
            "X:/a",
            "foo.",
            "file.txt ",
            "CON.exe",
            "LPT3",
            "/tmp/x",
        ] {
            assert!(!leaf(n), "{}", n);
        }
    }
    #[test]
    fn corrupt_embedded_assets_are_rejected_before_writing() {
        let bad = Product {
            id: "X",
            name: "X",
            version: "0.1.0",
            color: [0; 3],
            intro: "",
            note: "",
            assets: &[Asset {
                name: "test.exe",
                bytes: b"bad",
                digest: "000",
            }],
        };
        assert!(bad.validate().is_err());
    }
}
