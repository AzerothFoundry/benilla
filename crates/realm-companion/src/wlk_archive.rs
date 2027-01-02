//! Read-only Wrath 3.3 archive selection for the local cache builder.
//! This is deliberately not a glob: later custom packs can contain incompatible
//! DBC rows, models and even MPQ offsets outside the original 32-bit envelope.
use anyhow::{bail, ensure, Context, Result};
use benilla_mpq::Archive;
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};

pub struct Archives {
    // Highest priority first. A deletion or failed read shadows every lower copy.
    mounts: Vec<Archive>,
    pub skipped_patch: bool,
    failure: OnceLock<String>,
}

type Directory = HashMap<String, PathBuf>;

fn directory(root: &Path) -> Result<Directory> {
    let mut entries = Directory::new();
    for item in fs::read_dir(root).with_context(|| format!("无法读取 {}", root.display()))? {
        let entry = item?;
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name.is_ascii() && (name.ends_with(".mpq") || name.len() == 4) {
            ensure!(
                entries.insert(name.clone(), entry.path()).is_none(),
                "重复目录或文件名：{name}"
            );
        }
    }
    Ok(entries)
}

fn mount(mounts: &mut Vec<Archive>, dir: &Directory, name: &str, required: bool) -> Result<()> {
    if let Some(path) = dir.get(name) {
        mounts.push(
            Archive::open_wrath(path)
                .with_context(|| format!("无法读取 WLK 资源包：{}", path.display()))?,
        );
    } else if required {
        bail!("缺少 WLK 资源包：{name}");
    }
    Ok(())
}

fn normalized(name: &str) -> Option<String> {
    if name.is_empty()
        || name.len() > 512
        || !name.is_ascii()
        || name.contains(':')
        || name.bytes().any(|b| b.is_ascii_control())
        || name
            .split(['/', '\\'])
            .any(|s| matches!(s, "" | "." | ".."))
    {
        return None;
    }
    Some(name.replace('/', "\\").to_ascii_lowercase())
}

fn newer_patch(path: &Path) -> Result<bool> {
    use std::io::Read;
    let mut header = [0u8; 14];
    fs::File::open(path)?.read_exact(&mut header)?;
    Ok(header.starts_with(b"MPQ\x1a") && u16::from_le_bytes([header[12], header[13]]) > 1)
}

#[test]
fn optional_patch_detection_checks_the_format_not_the_filename() {
    let path = std::env::temp_dir().join(format!("companion-patch-{}.tmp", std::process::id()));
    let mut header = [0u8; 14];
    header[..4].copy_from_slice(b"MPQ\x1a");
    for version in [0, 1, 2, 3] {
        header[12] = version;
        fs::write(&path, header).unwrap();
        assert_eq!(newer_patch(&path).unwrap(), version > 1);
    }
    fs::remove_file(path).unwrap();
}

impl Archives {
    pub fn open(path: &Path) -> Result<Self> {
        let mut data = directory(path)?;
        if let Some(root) = data
            .get("data")
            .filter(|_| !data.contains_key("lichking.mpq"))
        {
            data = directory(root)?;
        }
        let mut mounts = Vec::new();
        for name in [
            "common.mpq",
            "common-2.mpq",
            "expansion.mpq",
            "lichking.mpq",
        ] {
            mount(&mut mounts, &data, name, true)?;
        }
        let mut locale = None;
        for lang in [
            "zhcn", "zhtw", "enus", "engb", "dede", "frfr", "eses", "esmx", "ruru", "kokr",
        ] {
            if let Some(root) = data.get(lang).filter(|p| p.is_dir()) {
                let dir = directory(root)?;
                if dir.contains_key(&format!("locale-{lang}.mpq")) {
                    locale = Some((lang, dir));
                    break;
                }
            }
        }
        let (lang, local) = locale.context("缺少 WLK 语言包，请选择包含语言目录的 Data")?;
        if lang == "zhcn" {
            mount(&mut mounts, &data, "alternate.mpq", false)?;
        }
        for prefix in [
            "base",
            "speech",
            "locale",
            "expansion-speech",
            "expansion-locale",
            "lichking-speech",
            "lichking-locale",
        ] {
            mount(
                &mut mounts,
                &local,
                &format!("{prefix}-{lang}.mpq"),
                prefix == "locale",
            )?;
        }
        // A newer custom patch can reuse the optional 3.3 archive name.
        // Treat the base and locale of that patch as a pair. All earlier
        // archives and any malformed supported archive still fail closed.
        let mut skipped_patch = false;
        for suffix in ["", "-2", "-3"] {
            if suffix == "-3" {
                for path in [
                    data.get("patch-3.mpq"),
                    local.get(&format!("patch-{lang}-3.mpq")),
                ]
                .into_iter()
                .flatten()
                {
                    if newer_patch(path)? {
                        eprintln!("跳过非 WLK 格式的 patch-3 补丁组：{}", path.display());
                        skipped_patch = true;
                        break;
                    }
                }
                if skipped_patch {
                    continue;
                }
            }
            mount(&mut mounts, &data, &format!("patch{suffix}.mpq"), false)?;
            mount(
                &mut mounts,
                &local,
                &format!("patch-{lang}{suffix}.mpq"),
                false,
            )?;
        }
        mounts.reverse();
        let chain = Self {
            skipped_patch,
            mounts,
            failure: OnceLock::new(),
        };
        let toc = chain.read("Interface\\FrameXML\\FrameXML.toc");
        chain.check()?;
        ensure!(
            toc.as_ref().is_some_and(|b| String::from_utf8_lossy(b)
                .lines()
                .any(|line| line.trim_start_matches(['#', ' ']).trim() == "Interface: 30300")),
            "需要 WLK 3.3 客户端的 FrameXML（30300）"
        );
        Ok(chain)
    }

    fn source(&self, name: &str) -> Option<&Archive> {
        self.mounts
            .iter()
            .find(|a| a.contains(name))
            .filter(|a| !a.is_delete_marker(name))
    }

    fn read_from(&self, archive: &Archive, name: &str) -> Option<Vec<u8>> {
        match archive.read_wrath_file(name) {
            Ok(bytes) => Some(bytes),
            Err(error) => {
                let _ = self.failure.set(format!(
                    "{} 中的 {name} 读取失败：{error}",
                    archive.path().display()
                ));
                None
            }
        }
    }

    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        let name = normalized(name)?;
        self.read_from(self.source(&name)?, &name)
    }

    /// Only discoverable names. A localized update can omit (listfile) entirely:
    /// probe known paths through the whole chain, independent of this enumeration.
    pub fn names(&self) -> Vec<String> {
        let mut names = BTreeSet::new();
        let mut budget = 64 * 1024 * 1024usize;
        for archive in &self.mounts {
            let Some(size) = archive.file_size("(listfile)") else {
                continue;
            };
            if archive.is_delete_marker("(listfile)") {
                continue;
            }
            if size as usize > budget || size > 24 * 1024 * 1024 {
                let _ = self.failure.set("WLK 资源包文件清单过大".into());
                return Vec::new();
            }
            budget -= size as usize;
            let Some(bytes) = self.read_from(archive, "(listfile)") else {
                return Vec::new();
            };
            for line in String::from_utf8_lossy(&bytes).lines() {
                if let Some(name) = normalized(line) {
                    if names.len() >= 750_000 {
                        let _ = self.failure.set("WLK 资源包文件数量异常".into());
                        return Vec::new();
                    }
                    names.insert(name);
                }
            }
        }
        names
            .into_iter()
            .filter(|name| self.source(name).is_some())
            .collect()
    }

    /// Optional, absent assets are normal. A damaged file must abort the cache
    /// transaction, even when the caller used an optional lookup.
    pub fn check(&self) -> Result<()> {
        if let Some(error) = self.failure.get() {
            bail!("{error}")
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_relative_and_case_folded() {
        assert_eq!(
            normalized("Interface/Icons/a.BLP").as_deref(),
            Some("interface\\icons\\a.blp")
        );
        for n in ["", "../a", "a/../b", "C:\\a", "\\server", "a//b", "n\0"] {
            assert!(normalized(n).is_none());
        }
    }
}
