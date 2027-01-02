//! Collect only visual dependencies from the user's active patch chain.
//! Do not fall through a higher-priority deletion or copy a private catalog.
use anyhow::{ensure, Result};
use benilla_formats::Chain;
use std::collections::{BTreeSet, HashSet};

const RACES: &[&str] = &[
    "human", "orc", "dwarf", "nightelf", "scourge", "tauren", "gnome", "troll",
];
// Creature templates themselves are server data. Include the complete families
// of vanilla mounts, including the alternative skins that share each model.
const MOUNTS: &[&str] = &[
    "direwolf",
    "drake",
    "frostsabre",
    "kodobeast",
    "mechastrider",
    "mounteddeathknight",
    "mouthofkathune01",
    "nightmare",
    "ram",
    "raptor",
    "reindeer",
    "ridinghorse",
    "ridingraptor",
    "ridingsilithid",
    "ridingturtle",
    "stag",
    "tallstrider",
    "undeadhorse",
    "warhorse",
];

fn selected(path: &str) -> bool {
    let mut parts = path.split('\\');
    let root = parts.next().unwrap_or_default();
    let group = parts.next().unwrap_or_default();
    if path == "wow.ini" || path == "world\\maps\\azeroth\\azeroth.wdl" {
        return true;
    }
    let ext = path.rsplit_once('.').map_or("", |(_, ext)| ext);
    match (root, ext) {
        ("dbfilesclient", "dbc") | ("fonts", "ttf") => true,
        ("character", "blp" | "m2" | "skin") => RACES.contains(&group),
        ("item" | "particles" | "spells", "blp" | "m2" | "skin") => true,
        ("creature", "blp" | "m2" | "skin") => {
            MOUNTS.contains(&group) || group.starts_with("riding")
        }
        ("textures", "blp") => matches!(
            group,
            "spellchaineffects"
                | "weather"
                | "moon.blp"
                | "moon02.blp"
                | "moonglare.blp"
                | "suncenter.blp"
                | "sunglare.blp"
        ),
        ("xtextures", "blp") => matches!(group, "lava" | "river" | "ocean" | "slime" | "splash"),
        ("environments", "m2" | "blp") => group == "stars",
        ("interface", "m2" | "blp") => {
            matches!(group, "buttons" | "dialogframe" | "pvprankbadges")
                || matches!(
                    path,
                    "interface\\glues\\loadingbar\\loading-barborder.blp"
                        | "interface\\glues\\loadingbar\\loading-barfill.blp"
                )
                || path.starts_with("interface\\glues\\models\\ui_")
                || path.starts_with("interface\\glues\\common\\")
                || path.starts_with("interface\\glues\\character")
                || path == "interface\\icons\\inv_misc_questionmark.blp"
        }
        _ => false,
    }
}
// Skin and animation data are embedded during conversion. Keep the classic
// spell and UI formats and only replace the model families used by the avatar.
pub fn wrath_asset(path: &str) -> bool {
    (matches!(
        path.split('\\').next(),
        Some("character" | "item" | "creature")
    ) || [
        r"interface\glues\models\ui_bloodelf\",
        r"interface\glues\models\ui_draenei\",
        r"interface\glues\models\ui_deathknight\",
    ]
    .iter()
    .any(|prefix| path.starts_with(prefix)))
        && (path.ends_with(".m2") || path.ends_with(".blp"))
        && valid(path)
}

fn normalize(path: &str) -> String {
    path.trim().replace('/', "\\").to_ascii_lowercase()
}
fn valid(path: &str) -> bool {
    path.len() < 512
        && path.is_ascii()
        && !path.contains(':')
        && !path.bytes().any(|b| b.is_ascii_control())
        && path.split('\\').all(|p| !matches!(p, "" | "." | ".."))
}
fn add(chain: &Chain, files: &mut BTreeSet<String>, raw: &str) -> bool {
    let path = normalize(raw);
    valid(&path)
        && !files.contains(&path)
        && chain.contains(&path)
        && chain
            .archive_for(&path)
            .is_ok_and(|a| a.file_size(&path).is_some_and(|n| n > 0))
        && files.insert(path)
}
fn word(d: &[u8], pos: usize) -> Option<usize> {
    Some(u32::from_le_bytes(d.get(pos..pos + 4)?.try_into().ok()?) as usize)
}
fn block(d: &[u8], pos: usize, stride: usize) -> Option<&[u8]> {
    let count = word(d, pos)?;
    let start = word(d, pos + 4)?;
    d.get(start..start.checked_add(count.checked_mul(stride)?)?)
}
fn string(d: &[u8]) -> Option<&str> {
    std::str::from_utf8(d.split(|&b| b == 0).next()?)
        .ok()
        .filter(|p| !p.is_empty())
}
// The vanilla MD20 texture table and particle geometry/recursion filenames.
// Header offsets match benilla-m2 and benilla-formats::particles.
pub fn links(d: &[u8]) -> Vec<String> {
    let mut refs = Vec::new();
    if !d.starts_with(b"MD20") || !matches!(word(d, 4), Some(256..=263)) {
        return refs;
    }
    let mut record = |offset, model: bool| {
        if let Some(raw) = block(d, offset, 1).and_then(string) {
            let mut path = normalize(raw);
            if model && !path.ends_with(".m2") {
                if path.ends_with(".mdx") || path.ends_with(".mdl") {
                    path.truncate(path.len() - 4);
                }
                path.push_str(".m2");
            } else if !model && !path.rsplit('\\').next().unwrap_or("").contains('.') {
                path.push_str(".blp");
            }
            refs.push(path);
        }
    };
    for (off, size, fields) in [(0x5c, 16, &[8][..]), (0x13c, 0x1f8, &[24, 32][..])] {
        if let Some(rows) = block(d, off, size) {
            let base = word(d, off + 4).unwrap_or_default();
            for (i, _) in rows.chunks_exact(size).enumerate() {
                for field in fields {
                    record(base + i * size + field, off == 0x13c);
                }
            }
        }
    }
    refs
}

fn table(chain: &Chain, name: &str, fields: usize, mut f: impl FnMut(&[u8], &[u8])) -> Result<()> {
    let bytes = chain.read(&format!("DBFilesClient/{name}.dbc"))?;
    let stride = word(&bytes, 12).unwrap_or(0);
    ensure!(
        bytes.starts_with(b"WDBC") && stride >= fields * 4,
        "数据表格式错误：{name}"
    );
    let n = word(&bytes, 4).unwrap_or(usize::MAX);
    ensure!(
        bytes.len() >= 20 && n <= (bytes.len() - 20) / stride,
        "数据表记录越界：{name}"
    );
    let (rows, strings) = bytes[20..].split_at(n * stride);
    for row in rows.chunks_exact(stride) {
        f(row, strings);
    }
    Ok(())
}
fn field<'a>(row: &[u8], strings: &'a [u8], column: usize) -> Option<&'a str> {
    string(strings.get(word(row, column * 4)?..)?)
}
fn voices(chain: &Chain, files: &mut BTreeSet<String>) -> Result<()> {
    let mut kits = HashSet::new();
    table(chain, "EmotesTextSound", 5, |row, _| {
        if matches!(word(row, 8), Some(1..=8)) && matches!(word(row, 12), Some(0..=1)) {
            kits.insert(word(row, 16));
        }
    })?;
    table(chain, "SoundEntries", 24, |row, pool| {
        if !kits.contains(&word(row, 0)) {
            return;
        }
        let dir = field(row, pool, 23)
            .unwrap_or("")
            .trim_end_matches(['\\', '/']);
        for name in (3..13).filter_map(|i| field(row, pool, i)) {
            let path = if dir.is_empty() {
                name.to_owned()
            } else {
                format!("{dir}/{name}")
            };
            add(chain, files, &path);
        }
    })
}
pub fn plan(chain: &Chain) -> Result<Vec<String>> {
    let mut files = BTreeSet::new();
    for entry in chain.list()? {
        let path = normalize(&entry.name);
        if entry.size > 0 && valid(&path) && selected(&path) {
            files.insert(path);
        }
    }
    // Some patch archives omit readable models from their listfiles.
    // Resolve both attachment slots and race-specific helmets by DBC name.
    let mut models = BTreeSet::new();
    table(chain, "ItemDisplayInfo", 3, |row, pool| {
        for col in [1, 2] {
            if let Some(raw) = field(row, pool, col) {
                let name = normalize(raw);
                models.insert(
                    name.rsplit_once('.')
                        .map_or(name.as_str(), |(stem, _)| stem)
                        .to_owned(),
                );
            }
        }
    })?;
    for stem in models {
        for slot in ["weapon", "shoulder", "shield"] {
            add(
                chain,
                &mut files,
                &format!("item/objectcomponents/{slot}/{stem}.m2"),
            );
        }
        if stem.starts_with("helm") {
            for race in ["hu", "or", "dw", "ni", "sc", "ta", "gn", "tr"] {
                for sex in ["m", "f"] {
                    add(
                        chain,
                        &mut files,
                        &format!("item/objectcomponents/head/{stem}_{race}{sex}.m2"),
                    );
                }
            }
        }
    }
    voices(chain, &mut files)?;
    for (name, col) in [
        ("SpellVisualEffectName", 2),
        ("SpellChainEffects", 7),
        ("ItemVisualEffects", 1),
    ] {
        table(chain, name, col + 1, |row, pool| {
            if let Some(value) = field(row, pool, col) {
                let mut path = normalize(value);
                if path.ends_with(".mdx") || path.ends_with(".mdl") {
                    path.truncate(path.len() - 4);
                    path.push_str(".m2");
                }
                add(chain, &mut files, &path);
            }
        })?;
    }
    let mut todo: Vec<String> = files
        .iter()
        .filter(|f| f.ends_with(".m2"))
        .cloned()
        .collect();
    while let Some(model) = todo.pop() {
        for name in links(&chain.read(&model)?) {
            if add(chain, &mut files, &name) && name.ends_with(".m2") {
                todo.push(name);
            }
        }
    }
    Ok(files.into_iter().collect())
}

#[test]
fn retains_loading_art_and_undead_eye_texture() {
    for path in [
        r"interface\glues\loadingbar\loading-barborder.blp",
        r"interface\glues\loadingbar\loading-barfill.blp",
        r"character\scourge\male\nightelfmaleeyeglow.blp",
    ] {
        assert!(selected(path));
    }
}
