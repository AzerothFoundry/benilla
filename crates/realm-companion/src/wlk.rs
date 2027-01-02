//! A local Wrath visual overlay. The classic chain supplies the UI, animation
//! metadata and combat effects; it is never modified by this importer.
use crate::{cache_plan, wlk_archive::Archives, wlk_dbc, wlk_gallery, wlk_model};
use anyhow::{ensure, Context, Result};
use benilla_formats::Chain;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Cursor,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

pub fn detect(source: &Path) -> bool {
    fn has_lichking(dir: &Path) -> bool {
        fs::read_dir(dir).is_ok_and(|mut files| {
            files.any(|entry| {
                entry.is_ok_and(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .eq_ignore_ascii_case("lichking.mpq")
                })
            })
        })
    }
    !source.as_os_str().is_empty() && (has_lichking(source) || has_lichking(&source.join("Data")))
}

pub fn classic() -> Result<PathBuf> {
    let path = if let Some(path) = std::env::var_os("REALM_COMPANION_CLASSIC_DATA") {
        PathBuf::from(path)
    } else {
        std::env::current_exe()?
            .parent()
            .and_then(Path::parent)
            .context("无法定位应用资源")?
            .join("Resources/Data")
    };
    ensure!(
        path.is_dir() && !detect(&path),
        "缺少经典版基础资源，请使用包含本机经典版缓存的应用，或设置 REALM_COMPANION_CLASSIC_DATA"
    );
    Chain::open(&path).context("经典版基础资源不完整")?;
    Ok(path)
}

fn bodies() -> BTreeSet<String> {
    let mut models = BTreeSet::new();
    for race in [
        "human", "orc", "dwarf", "nightelf", "scourge", "tauren", "gnome", "troll", "bloodelf",
        "draenei",
    ] {
        for sex in ["male", "female"] {
            models.insert(format!(r"character\{race}\{sex}\{race}{sex}.m2"));
        }
    }
    models
}

fn model(archives: &Archives, path: &str, player: bool) -> Result<Vec<u8>> {
    let raw = archives.read(path).context("找不到模型")?;
    let converted = wlk_model::convert(path, &raw, |p| archives.read(p))?;
    let parsed = benilla_m2::parse_m2(&mut Cursor::new(converted.as_slice()))
        .map_err(|e| anyhow::anyhow!("无法解析转换的模型：{e}"))?;
    if player {
        ensure!(
            !parsed.model().vertices.is_empty() && !parsed.model().bones.is_empty(),
            "玩家模型缺少顶点或骨骼"
        );
    }
    Ok(converted)
}

pub fn check(path: &Path) -> Result<()> {
    let archives = Archives::open(path)?;
    for name in bodies() {
        model(&archives, &name, true).with_context(|| format!("WLK 角色模型不可用：{name}"))?;
    }
    archives.check()
}

pub struct Overlay {
    archives: Archives,
    generated: BTreeMap<String, Vec<u8>>,
    assets: BTreeSet<String>,
    players: BTreeSet<String>,
    skipped: AtomicUsize,
}

impl Overlay {
    pub fn open(source: &Path, classic: &Chain, paths: &mut Vec<String>) -> Result<Self> {
        let archives = Archives::open(source)?;
        let mut generated: BTreeMap<_, _> =
            wlk_dbc::build(|p| classic.read(p).ok(), |p| archives.read(p))?
                .into_iter()
                .map(|(path, data)| (path.to_ascii_lowercase(), data))
                .collect();
        let outfits = archives
            .read(r"DBFilesClient\CharStartOutfit.dbc")
            .context("缺少 WLK 初始装备表")?;
        generated.insert(
            r"companion\outfits.json".to_owned(),
            wlk_gallery::outfits(&outfits)?,
        );
        let players = bodies();
        let mut assets = BTreeSet::new();
        let mut artwork = BTreeSet::new();
        for name in archives.names() {
            if cache_plan::wrath_asset(&name) {
                assets.insert(name);
            } else if name.starts_with(r"interface\glues\charactercreate\")
                && name.ends_with(".blp")
            {
                artwork.insert(name);
            }
        }
        // Keep the classic atlases intact. These names must also resolve when
        // the newest localization pack has no (listfile).
        for key in ["races", "races2", "classes", "gender"] {
            artwork.insert(format!(
                r"interface\glues\charactercreate\ui-charactercreate-{key}.blp"
            ));
        }
        for name in [
            "glues-wow-wotlklogo.blp",
            "glue-panel-button-up-blue.blp",
            "glue-panel-button-down-blue.blp",
            "glue-panel-button-highlight-blue.blp",
        ] {
            artwork.insert(format!(r"interface\glues\common\{name}"));
        }
        for name in artwork {
            let bytes = archives
                .read(&name)
                .with_context(|| format!("缺少 WLK 建角素材：{name}"))?;
            ensure!(bytes.starts_with(b"BLP2"), "建角素材损坏：{name}");
            let basename = name.rsplit('\\').next().unwrap();
            generated.insert(format!(r"companion\wrath\{basename}"), bytes);
        }
        // Scene textures also live in world, dungeon and sky folders. Follow
        // the converted model references instead of pulling entire maps.
        for key in ["bloodelf", "draenei", "deathknight"] {
            let name = format!(r"interface\glues\models\ui_{key}\ui_{key}.m2");
            let scene = model(&archives, &name, false)
                .with_context(|| format!("无法转换建角场景：{name}"))?;
            assets.extend(
                cache_plan::links(&scene)
                    .into_iter()
                    .filter(|p| p.ends_with(".blp")),
            );
            generated.insert(name, scene);
        }
        archives.check()?;
        assets.extend(players.iter().cloned());
        paths.extend(assets.iter().cloned());
        paths.extend(generated.keys().cloned());
        paths.sort_unstable();
        paths.dedup();
        Ok(Self {
            archives,
            generated,
            assets,
            players,
            skipped: AtomicUsize::new(0),
        })
    }

    pub fn read(&self, classic: &Chain, path: &str) -> Result<Option<Vec<u8>>> {
        if let Some(table) = self.generated.get(path) {
            return Ok(Some(table.clone()));
        }
        if self.assets.contains(path) {
            if path.ends_with(".blp") {
                let bytes = self.archives.read(path).context("无法读取 WLK 纹理")?;
                ensure!(bytes.starts_with(b"BLP2"), "WLK 纹理头无效：{path}");
                return Ok(Some(bytes));
            }
            let player = self.players.contains(path);
            let converted = model(&self.archives, path, player);
            self.archives.check()?;
            match converted {
                Ok(bytes) => return Ok(Some(bytes)),
                Err(e) if player => {
                    return Err(e).with_context(|| format!("无法转换必需角色模型：{path}"))
                }
                Err(_) => {
                    self.skipped.fetch_add(1, Ordering::Relaxed);
                    if !classic.contains(path) {
                        return Ok(None);
                    }
                }
            }
        }
        classic.read(path).map(Some)
    }

    pub fn skipped_patch(&self) -> bool {
        self.archives.skipped_patch
    }
    pub fn finish(&self) -> Result<usize> {
        self.archives.check()?;
        Ok(self.skipped.load(Ordering::Relaxed))
    }
}

#[test]
fn player_models_are_explicit_even_without_a_listfile() {
    let paths = bodies();
    assert_eq!(paths.len(), 20);
    assert!(paths.contains(r"character\bloodelf\female\bloodelffemale.m2"));
    assert!(paths.contains(r"character\draenei\male\draeneimale.m2"));
}
