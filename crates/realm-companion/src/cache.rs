//! A per-profile, locally built visual cache. The original Data setting is never
//! replaced. A generation stays mounted until the last window releases its lease.
use anyhow::{bail, ensure, Context, Result};
use benilla_formats::{Chain, VANILLA_BASE_ORDER};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{SystemTime, UNIX_EPOCH},
};

const INDEX: &str = "current.json";
const VERSION: u32 = 1;
const OWNER: &[u8] = b"Realm Companion asset cache v1";
#[derive(Serialize, Deserialize)]
struct Record {
    version: u32,
    source: PathBuf,
    generation: String,
    count: usize,
    #[serde(default)]
    skipped: usize,
    #[serde(default)]
    skipped_patch: bool,
    bytes: u64,
    hashes: BTreeMap<String, String>,
}
#[derive(Default)]
struct Progress {
    done: AtomicUsize,
    total: AtomicUsize,
    cancel: AtomicBool,
}
impl Progress {
    fn check(&self) -> Result<()> {
        ensure!(!self.cancel.load(Ordering::Relaxed), "已取消生成");
        Ok(())
    }
}
fn root(config: &Path) -> PathBuf {
    config.with_extension("resources-v1")
}
pub fn root_for(config: &Path, source: &Path) -> PathBuf {
    let wrath = config.with_extension("resources-wlk-v1");
    if crate::wlk::detect(source)
        || (!source.as_os_str().is_empty()
            && !source.is_dir()
            && read_record(&wrath).is_ok_and(|r| r.source == source))
    {
        wrath
    } else {
        root(config)
    }
}

fn regular_folder(dir: &Path) -> bool {
    dir.symlink_metadata()
        .is_ok_and(|m| m.is_dir() && !m.is_symlink())
}
fn lock(root: &Path) -> Result<File> {
    fs::create_dir_all(root)?;
    ensure!(regular_folder(root), "缓存目录不能是符号链接");
    let path = root.join("writer.lock");
    ensure!(!path.is_symlink(), "锁文件无效");
    let f = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    f.try_lock().context("其他窗口正在处理缓存，稍后重试")?;
    Ok(f)
}
fn generation_name(s: &str) -> bool {
    s.strip_prefix("gen-")
        .is_some_and(|v| v.len() == 32 && v.bytes().all(|b| b.is_ascii_hexdigit()))
}
fn read_record(root: &Path) -> Result<Record> {
    let record: Record = serde_json::from_slice(&fs::read(root.join(INDEX))?)?;
    ensure!(
        record.version == VERSION && generation_name(&record.generation),
        "缓存索引无效"
    );
    Ok(record)
}
fn digest(path: &Path) -> Result<String> {
    let mut h = blake3::Hasher::new();
    std::io::copy(&mut File::open(path)?, &mut h)?;
    Ok(h.finalize().to_hex().to_string())
}
fn validate_source(path: &Path) -> Result<Chain> {
    ensure!(path.is_dir(), "请先选择有效的原游戏 Data 目录");
    let mut chain = Chain::open(path).context("无法加载原始 MPQ")?;
    for name in [
        "ItemDisplayInfo",
        "CharSections",
        "ChrRaces",
        "CreatureModelData",
        "CreatureDisplayInfo",
        "Spell",
        "SpellVisualKit",
        "EmotesTextSound",
    ] {
        let bytes = chain.read(&format!("DBFilesClient/{name}.dbc"))?;
        ensure!(bytes.starts_with(b"WDBC"), "数据表损坏：{name}");
    }
    benilla_formats::load_item_display_catalog(&mut chain)?;
    benilla_formats::load_chr_races(&mut chain)?;
    benilla_formats::CharSections::load(&mut chain)?;
    benilla_formats::load_creature_catalog(&mut chain)?;
    benilla_formats::load_spell_visual_catalog(&mut chain)?;
    benilla_formats::load_emote_sound_catalog(&mut chain)?;
    for race in [
        "human", "orc", "dwarf", "nightelf", "scourge", "tauren", "gnome", "troll",
    ] {
        for sex in ["male", "female"] {
            let model = format!("character/{race}/{sex}/{race}{sex}.m2");
            ensure!(
                chain.read(&model)?.starts_with(b"MD20"),
                "缺少角色模型：{model}"
            );
        }
    }
    crate::skin::WowSkin::load(path, &bevy_egui::egui::Context::default())
        .map_err(anyhow::Error::msg)?;
    Ok(chain)
}
fn inspect(root: &Path, record: &Record) -> Result<(String, File)> {
    let dir = root.join(&record.generation);
    ensure!(
        regular_folder(root) && regular_folder(&dir) && regular_folder(&dir.join("Data")),
        "缓存目录缺失"
    );
    ensure!(
        dir.join("owner").symlink_metadata()?.is_file(),
        "缓存标记无效"
    );
    let lease = File::open(dir.join("owner"))?;
    lease.try_lock_shared().context("缓存正在清理")?;
    ensure!(fs::read(dir.join("owner"))? == OWNER, "缓存标记异常");
    let data = dir.join("Data");
    ensure!(
        record.hashes.len() == VANILLA_BASE_ORDER.len()
            && fs::read_dir(&data)?
                .filter_map(Result::ok)
                .filter(|e| e
                    .file_name()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .ends_with(".mpq"))
                .count()
                == record.hashes.len(),
        "缓存文件数量异常"
    );
    let mut bytes = 0;
    for &name in VANILLA_BASE_ORDER {
        let f = data.join(name);
        bytes += f.metadata()?.len();
        ensure!(
            f.symlink_metadata()?.is_file() && record.hashes.get(name) == Some(&digest(&f)?),
            "校验失败：{name}"
        );
    }
    ensure!(
        bytes == record.bytes && record.count > 0,
        "缓存索引与文件不符"
    );
    Chain::open(&data)?;
    Ok((data.to_str().context("目录不是 UTF-8")?.to_owned(), lease))
}
// Delete only our own marker-bearing generations under the fixed cache root.
// An exclusive marker lock cannot be acquired while another instance reads it.
fn collect(root: &Path) {
    if !regular_folder(root) {
        return;
    }
    let keep = match read_record(root) {
        Ok(r) => Some(r.generation),
        Err(_) if root.join(INDEX).exists() => return,
        Err(_) => None,
    };
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        let Some(name) = dir.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !generation_name(name) || keep.as_deref() == Some(name) || !regular_folder(&dir) {
            continue;
        }
        let owner = dir.join("owner");
        if owner.is_symlink() || fs::read(&owner).ok().as_deref() != Some(OWNER) {
            continue;
        }
        let Ok(handle) = OpenOptions::new().read(true).write(true).open(&owner) else {
            continue;
        };
        if handle.try_lock().is_err() {
            continue;
        }
        // Writer lock serializes cleanup. A Windows reader may still hold a data
        // file briefly at process exit, in which case leave it for next startup.
        drop(handle);
        let _ = fs::remove_dir_all(dir);
    }
}
struct Pending(PathBuf);
impl Drop for Pending {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

fn build(root: &Path, source: &Path, progress: &Progress) -> Result<Record> {
    let _guard = lock(root)?;
    collect(root);
    let wrath = crate::wlk::detect(source);
    let chain = if wrath {
        validate_source(&crate::wlk::classic()?).context("经典版基础资源检查失败")?
    } else {
        validate_source(source)?
    };
    ensure!(
        !source.canonicalize()?.starts_with(root.canonicalize()?),
        "请使用原游戏 Data 目录，不可从缓存生成缓存"
    );
    progress.check()?;
    let mut paths = crate::cache_plan::plan(&chain)?;
    let overlay = if wrath {
        Some(crate::wlk::Overlay::open(source, &chain, &mut paths)?)
    } else {
        None
    };
    progress.check()?;
    ensure!(!paths.is_empty(), "找不到桌宠资源");
    progress.total.store(paths.len() * 2, Ordering::Relaxed);
    let name = format!(
        "gen-{:032x}",
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
    );
    let dir = root.join(&name);
    fs::create_dir(&dir)?;
    let mut pending = Pending(dir.clone());
    fs::write(dir.join("owner"), OWNER)?;
    let data = dir.join("Data");
    fs::create_dir(&data)?;
    let mut groups: Vec<Vec<String>> = vec![Vec::new(); VANILLA_BASE_ORDER.len()];
    for path in &paths {
        // Split large characters and other assets deterministically across the
        // ten archive names the vanilla directory loader requires.
        let index = usize::from(blake3::hash(path.as_bytes()).as_bytes()[0]) % groups.len();
        groups[index].push(path.clone());
    }
    let mut hashes = BTreeMap::new();
    let mut bytes = 0;
    // Hash the actual converted bytes before packing. Re-reading a source MPQ
    // cannot verify a translated model, and converting all tracks twice is costly.
    let write_shard = |(archive, group): (&&str, &Vec<String>)| -> Result<_> {
        progress.check()?;
        let output = data.join(archive);
        let mut checks = Vec::new();
        crate::cache_pack::write(&output, group, |p| {
            progress.check()?;
            let content = match &overlay {
                Some(wlk) => wlk.read(&chain, p),
                None => chain.read(p).map(Some),
            }
            .with_context(|| format!("读取资源失败：{p}"))?;
            if let Some(bytes) = &content {
                checks.push((p.to_owned(), blake3::hash(bytes)));
            } else {
                // An omitted optional model has no readback step.
                progress.done.fetch_add(1, Ordering::Relaxed);
            }
            progress.done.fetch_add(1, Ordering::Relaxed);
            Ok(content)
        })
        .with_context(|| format!("写入 {archive} 失败"))?;
        Ok((
            (*archive).to_owned(),
            output.metadata()?.len(),
            digest(&output)?,
            checks,
        ))
    };
    let shards = VANILLA_BASE_ORDER.iter().zip(&groups).collect::<Vec<_>>();
    let mut checks = Vec::with_capacity(paths.len());
    for batch in shards.chunks(if wrath { 4 } else { 1 }) {
        thread::scope(|scope| -> Result<()> {
            let workers = batch
                .iter()
                .map(|&args| scope.spawn(move || write_shard(args)))
                .collect::<Vec<_>>();
            for worker in workers {
                let (archive, size, hash, entries) = worker
                    .join()
                    .map_err(|_| anyhow::anyhow!("资源转换线程异常"))??;
                hashes.insert(archive, hash);
                bytes += size;
                checks.extend(entries);
            }
            Ok(())
        })?;
    }
    let skipped = overlay
        .as_ref()
        .map(crate::wlk::Overlay::finish)
        .transpose()?
        .unwrap_or(0);
    let trial = validate_source(&data).context("新缓存资源检查失败")?;
    for (path, expected) in &checks {
        progress.check()?;
        ensure!(
            blake3::hash(&trial.read(path)?) == *expected,
            "回读内容不一致：{path}"
        );
        progress.done.fetch_add(1, Ordering::Relaxed);
    }
    if wrath {
        crate::wlk_gallery::Gallery::load(&data).context("WLK 试穿数据校验失败")?;
    }
    drop(trial);
    progress.check()?;
    let record = Record {
        version: VERSION,
        source: source.to_owned(),
        generation: name,
        count: checks.len(),
        skipped,
        skipped_patch: overlay
            .as_ref()
            .is_some_and(crate::wlk::Overlay::skipped_patch),
        bytes,
        hashes,
    };
    crate::settings::write_locked(&root.join(INDEX), &record).map_err(anyhow::Error::msg)?;
    pending.0.clear();
    collect(root);
    Ok(record)
}
fn clear(root: &Path, source: &Path, progress: &Progress) -> Result<()> {
    progress.check()?;
    let _guard = lock(root)?;
    if root.join(INDEX).exists() {
        if crate::wlk::detect(source) {
            crate::wlk::check(source).context("WLK 原目录不可用，已保留缓存")?;
            validate_source(&crate::wlk::classic()?).context("经典版基础资源不可用，已保留缓存")?;
        } else {
            validate_source(source).context("原目录不可用，已保留缓存")?;
        }
        ensure!(
            !source.canonicalize()?.starts_with(root.canonicalize()?),
            "原目录必须位于缓存之外"
        );
        progress.check()?;
        fs::remove_file(root.join(INDEX))?;
    }
    collect(root);
    Ok(())
}

fn optional_note(skipped: usize, patch: bool) -> String {
    if patch {
        return format!(" · 跳过新版 patch-3 补丁组 · {skipped} 个可选模型回退或跳过");
    }
    if skipped == 0 {
        String::new()
    } else {
        format!(" · {skipped} 个可选模型回退或跳过")
    }
}

#[derive(Default)]
pub(crate) struct CacheUi {
    config: PathBuf,
    root: PathBuf,
    source: PathBuf,
    pub(crate) mounted: Option<String>,
    lease: Option<File>,
    progress: Arc<Progress>,
    worker: Option<JoinHandle<Result<Option<Record>>>>,
    status: String,
    ready: bool,
    failed: bool,
    restart: bool,
    pub(crate) confirm_clear: bool,
}
impl CacheUi {
    pub(crate) fn runtime(config: &Path, source: &str) -> Self {
        let mut state = Self::open(config, source);
        if crate::wlk::detect(Path::new(source)) && state.mounted.is_none() {
            match crate::wlk::classic() {
                Ok(path) => {
                    state.mounted = Some(path.to_string_lossy().into_owned());
                    state.status = "暂用经典版素材，请提取 WLK 资源后重启。".into();
                }
                Err(error) => {
                    state.failed = true;
                    state.status = error.to_string();
                }
            }
        } else if cfg!(target_os = "macos") && state.mounted.is_none() {
            let bundled = std::env::current_exe().ok().and_then(|exe| {
                let contents = exe.parent()?.parent()?;
                Some(contents.join("Resources/Data"))
            });
            if let Some(data) = bundled.filter(|d| d.is_dir()) {
                if (source.is_empty() || Chain::open(Path::new(source)).is_err())
                    && Chain::open(&data).is_ok()
                {
                    state.mounted = Some(data.to_string_lossy().into_owned());
                    state.status = "正在使用应用内置素材".into();
                }
            }
        }
        state
    }

    pub(crate) fn open(config: &Path, source: &str) -> Self {
        let mut state = Self {
            config: config.to_owned(),
            root: root_for(config, Path::new(source)),
            source: source.into(),
            status: "当前使用原游戏目录".into(),
            mounted: None,
            lease: None,
            progress: Arc::default(),
            worker: None,
            ready: false,
            failed: false,
            restart: false,
            confirm_clear: false,
        };
        if !state.root.exists() {
            return state;
        }
        if let Ok(_lock) = lock(&state.root) {
            collect(&state.root);
        }
        if !state.root.join(INDEX).exists() {
            return state;
        }
        state.ready = true;
        match read_record(&state.root).and_then(|r| {
            if r.source != state.source {
                bail!("原目录已更换，请重新生成缓存")
            }
            let (data, lease) = inspect(&state.root, &r)?;
            Ok((data, lease, r.bytes, r.skipped, r.skipped_patch))
        }) {
            Ok((data, lease, bytes, skipped, skipped_patch)) => {
                state.mounted = Some(data);
                state.lease = Some(lease);
                let kind = if state.root == root(config) {
                    ""
                } else {
                    "WLK "
                };
                state.status = format!(
                    "正在使用{kind}精简缓存 · {:.1} MiB{}",
                    bytes as f64 / 1048576.,
                    optional_note(skipped, skipped_patch)
                );
            }
            Err(err) => {
                state.failed = true;
                state.status = format!("缓存不可用，回退原目录：{err}");
            }
        }
        state
    }
    pub(crate) fn poll(&mut self, configured: &str) {
        if self.source != Path::new(configured) {
            self.source = configured.into();
            self.root = root_for(&self.config, &self.source);
            self.ready = self.root.join(INDEX).is_file();
            self.failed = false;
            self.confirm_clear = false;
            self.restart = true;
            self.status = "资源目录已改变，重启后读取新目录。".into();
        }
        if self.worker.as_ref().is_some_and(|w| w.is_finished()) {
            let handle = self.worker.take().unwrap();
            let response = handle
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("后台任务异常，请重试")));
            self.failed = response.is_err();
            self.status = match response {
                Ok(Some(r)) => {
                    self.ready = self.root.join(INDEX).is_file();
                    self.restart = true;
                    if r.source != self.source {
                        "生成期间目录已更改，请为新目录重新生成。".into()
                    } else {
                        format!(
                            "缓存已验证 · {} 项 · {:.1} MiB{}，重启后使用",
                            r.count,
                            r.bytes as f64 / 1048576.,
                            optional_note(r.skipped, r.skipped_patch)
                        )
                    }
                }
                Ok(None) => {
                    self.ready = false;
                    self.restart = self.mounted.is_some();
                    if self.restart {
                        "已切回原目录，重启后生效。所有使用缓存的窗口退出后释放空间。"
                    } else {
                        "已清除，下次启动使用原目录。"
                    }
                    .into()
                }
                Err(e) => format!("{e:#}"),
            };
        }
    }
    fn run(&mut self, remove: bool) {
        if self.busy() {
            return;
        }
        self.failed = false;
        self.confirm_clear = false;
        self.progress = Arc::new(Progress::default());
        let progress = self.progress.clone();
        let root = self.root.clone();
        let source = self.source.clone();
        self.status = if remove {
            "正在检查原始目录…"
        } else {
            "正在分析资源依赖… "
        }
        .into();
        match thread::Builder::new()
            .name("companion-cache".into())
            .spawn(move || {
                if remove {
                    clear(&root, &source, &progress).map(|_| None)
                } else {
                    build(&root, &source, &progress).map(Some)
                }
            }) {
            Ok(handle) => self.worker = Some(handle),
            Err(e) => {
                self.failed = true;
                self.status = e.to_string()
            }
        }
    }
    pub(crate) fn start(&mut self) {
        self.run(false)
    }
    pub(crate) fn clear(&mut self) {
        self.run(true)
    }
    pub(crate) fn cancel(&mut self) {
        self.progress.cancel.store(true, Ordering::Relaxed)
    }
    pub(crate) fn busy(&self) -> bool {
        self.worker.is_some()
    }
    pub(crate) fn ready(&self) -> bool {
        self.ready
    }
    pub(crate) fn failed(&self) -> bool {
        self.failed
    }
    pub(crate) fn restart_needed(&self) -> bool {
        self.restart
    }
    pub(crate) fn progress(&self) -> Option<f32> {
        let total = self.progress.total.load(Ordering::Relaxed);
        (self.busy() && total > 0)
            .then(|| self.progress.done.load(Ordering::Relaxed) as f32 / total as f32)
    }
    pub(crate) fn status(&self) -> String {
        match self.progress() {
            Some(p) if p < 0.5 => "正在提取游戏资源…".into(),
            Some(_) => "正在校验缓存…".into(),
            None => self.status.clone(),
        }
    }
}
impl Drop for CacheUi {
    fn drop(&mut self) {
        self.cancel();
        if self.lease.take().is_some() {
            if let Ok(_guard) = lock(&self.root) {
                collect(&self.root)
            }
        }
    }
}
pub(crate) fn cli(action: &str, config: &Path, source: &str) -> Result<()> {
    let root = root_for(config, Path::new(source));
    match action {
        "--cache-build" => {
            let r = build(&root, Path::new(source), &Progress::default())?;
            println!(
                "{} files, {} bytes, {} optional fallbacks or omissions, restart to use cache",
                r.count, r.bytes, r.skipped
            );
        }
        "--cache-clear" => clear(&root, Path::new(source), &Progress::default())?,
        _ => {
            let state = CacheUi::open(config, source);
            println!("{}", state.status());
            if let Some(data) = state.mounted.as_ref() {
                println!("{data}");
            } else {
                bail!("未挂载缓存")
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Sandbox(PathBuf);
    impl Sandbox {
        fn new() -> Self {
            let d = std::env::temp_dir().join(format!(
                "rc-local-cache-{:?}-{}-{}",
                thread::current().id(),
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir(&d).unwrap();
            Self(d)
        }
        fn config(&self) -> PathBuf {
            self.0.join("settings.json")
        }
    }
    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn generation(dir: &Path, id: u32) -> PathBuf {
        let path = dir.join(format!("gen-{id:032x}"));
        fs::create_dir_all(path.join("Data")).unwrap();
        fs::write(path.join("owner"), OWNER).unwrap();
        path
    }
    #[test]
    fn switching_versions_keeps_their_cache_roots_separate() {
        let sandbox = Sandbox::new();
        let source = sandbox.0.join("Data");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("LiChKiNg.MPQ"), b"broken").unwrap();
        let config = sandbox.config();
        let classic = root(&config);
        let wrath = config.with_extension("resources-wlk-v1");
        let mut state = CacheUi::open(&config, "original");
        assert_eq!(state.root, classic);
        state.poll(source.to_str().unwrap());
        assert_eq!(state.root, wrath);
        assert_eq!(root_for(&config, &sandbox.0), wrath);
        state.poll("original");
        assert_eq!(state.root, classic);
    }

    #[test]
    fn interrupted_or_in_use_cache_is_collected_only_when_safe() {
        let sandbox = Sandbox::new();
        let dir = root(&sandbox.config());
        let protected = generation(&dir, 1);
        let retired = generation(&dir, 2);
        let interrupted = generation(&dir, 3);
        let unrelated = generation(&dir, 4);
        fs::write(unrelated.join("owner"), "other").unwrap();
        let rec = Record {
            version: VERSION,
            source: "/not-mounted".into(),
            generation: "gen-00000000000000000000000000000001".into(),
            count: 1,
            skipped: 0,
            skipped_patch: false,
            bytes: 100,
            hashes: Default::default(),
        };
        crate::settings::write_locked(&dir.join(INDEX), &rec).unwrap();
        let lease = File::open(retired.join("owner")).unwrap();
        lease.lock_shared().unwrap();
        collect(&dir);
        assert!(
            protected.exists() && retired.exists() && unrelated.exists() && !interrupted.exists()
        );
        drop(lease);
        collect(&dir);
        assert!(protected.exists() && unrelated.exists() && !retired.exists());
        assert!(clear(&dir, Path::new(""), &Progress::default()).is_err());
        assert!(protected.exists() && dir.join(INDEX).is_file());
    }
    #[test]
    fn bad_inputs_cannot_publish_or_delete_an_existing_generation() {
        let sandbox = Sandbox::new();
        let dir = root(&sandbox.config());
        let _old = generation(&dir, 1);
        let index = dir.join(INDEX);
        fs::write(&index, b"broken").unwrap();
        assert!(build(&dir, &sandbox.0, &Progress::default()).is_err());
        assert_eq!(fs::read(&index).unwrap(), b"broken");
        let state = CacheUi::open(&sandbox.config(), "original");
        assert!(state.failed() && state.ready() && state.mounted.is_none());
        assert!(!generation_name("gen-../../outside"));
        assert!(!generation_name("gen-0000000000000000000000000000000/"));
    }
    #[test]
    fn writer_lock_is_exclusive_and_cancel_is_observed() {
        let sandbox = Sandbox::new();
        let dir = root(&sandbox.config());
        let guard = lock(&dir).unwrap();
        assert!(lock(&dir).is_err());
        drop(guard);
        assert!(lock(&dir).is_ok());
        let mut cache = CacheUi::default();
        cache.cancel();
        assert!(cache.progress.check().is_err());
        fs::write(dir.join(INDEX), b"unchanged").unwrap();
        assert!(clear(&dir, &sandbox.0, &cache.progress).is_err());
        assert_eq!(fs::read(dir.join(INDEX)).unwrap(), b"unchanged");
    }
    #[test]
    fn retry_after_failure_finishes_without_stalling_the_ui() {
        let sandbox = Sandbox::new();
        let mut state = CacheUi::open(&sandbox.config(), "");
        for _ in 0..2 {
            state.start();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
            while state.busy() {
                assert!(std::time::Instant::now() < deadline);
                state.poll("");
                thread::sleep(std::time::Duration::from_millis(3));
            }
            assert!(state.failed() && !state.ready() && !state.restart_needed());
        }
    }
}
