//! Appearance choices for the local fitting room, read from the same converted
//! cache as the renderer. Never advertise these as server-side creation options.
use anyhow::{ensure, Context, Result};
use benilla_formats::Chain;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

type Values = BTreeSet<u8>;

#[derive(Default)]
struct Choices {
    skins: Values,
    faces: BTreeMap<u8, Values>,
    hair: BTreeMap<u8, Values>,
    features: Values,
}

// Each editor dial can change independently. Keep the first (native default)
// variation and only offer other variations with every offered colour.
fn grid(mut by_style: BTreeMap<u8, Values>) -> Result<(Values, Values)> {
    by_style.retain(|_, colors| !colors.is_empty());
    let colors = by_style
        .first_key_value()
        .context("没有可用的外观纹理")?
        .1
        .clone();
    let styles = by_style
        .into_iter()
        .filter_map(|(style, available)| colors.is_subset(&available).then_some(style))
        .collect();
    Ok((styles, colors))
}

impl Choices {
    fn finish(mut self) -> Result<Value> {
        for colors in self.faces.values_mut() {
            colors.retain(|c| self.skins.contains(c));
        }
        let (face, skin) = grid(self.faces)?;
        let (hair_style, hair_color) = grid(self.hair)?;
        ensure!(!self.features.is_empty(), "缺少面部特征");
        Ok(json!({
            "face":face, "skin":skin, "hair_style":hair_style,
            "hair_color":hair_color, "facial_hair":self.features,
        }))
    }
}

fn number(data: &[u8]) -> u32 {
    u32::from_le_bytes(data[..4].try_into().unwrap())
}

// Both tables have fixed, unpacked 32-bit columns in the converted cache.
fn records<const N: usize>(data: &[u8], mut visit: impl FnMut([u32; N], &[u8])) -> Result<()> {
    ensure!(
        data.len() >= 20
            && &data[..4] == b"WDBC"
            && number(&data[8..]) as usize == N
            && number(&data[12..]) as usize == 4 * N,
        "WLK 外观表布局不匹配"
    );
    let count = number(&data[4..]) as usize;
    let bytes = number(&data[16..]) as usize;
    ensure!(
        count <= 250_000 && 20 + count * 4 * N + bytes == data.len(),
        "WLK 外观表尺寸错误"
    );
    let (rows, strings) = data[20..].split_at(count * 4 * N);
    for row in rows.as_chunks::<4>().0.as_chunks::<N>().0 {
        visit(row.map(u32::from_le_bytes), strings);
    }
    Ok(())
}

pub fn load(data: &Path) -> Result<Value> {
    let mut chain = Chain::open(data)?;
    let mut choices = BTreeMap::new();
    for race in [1, 2, 3, 4, 5, 6, 7, 8, 10, 11] {
        for sex in [0, 1] {
            choices.insert((race, sex), Choices::default());
        }
    }
    let facial = chain.read(r"DBFilesClient\CharacterFacialHairStyles.dbc")?;
    records::<9>(&facial, |r, _| {
        if let (Some(set), Ok(id)) = (choices.get_mut(&(r[0], r[1])), u8::try_from(r[2])) {
            set.features.insert(id);
        }
    })?;
    let sections = chain.read(r"DBFilesClient\CharSections.dbc")?;
    let textures = benilla_formats::CharSections::load(&mut chain)?;
    records::<10>(&sections, |r, strings| {
        let Some(set) = choices.get_mut(&(r[1], r[2])) else {
            return;
        };
        if r[9] & 1 != 0 {
            return;
        }
        let (Ok(style), Ok(color)) = (u8::try_from(r[4]), u8::try_from(r[5])) else {
            return;
        };
        let present = |offset: u32| {
            let Some(tail) = strings.get(offset as usize..) else {
                return false;
            };
            let Some(end) = tail.iter().take(512).position(|b| *b == 0) else {
                return false;
            };
            end > 0 && std::str::from_utf8(&tail[..end]).is_ok_and(|path| chain.contains(path))
        };
        match r[3] {
            0 if style == 0 && present(r[6]) => {
                set.skins.insert(color);
            }
            1 if present(r[6]) && present(r[7]) => {
                set.faces.entry(style).or_default().insert(color);
            }
            3 => {
                // Tauren hairstyles are horns. Their authored hair paths are
                // placeholders; retain horn geometry with the native base colour.
                let usable = if r[1] == 6 {
                    color == 0
                } else {
                    textures
                        .hair_mesh_texture(r[1] as u8, r[2] as u8, style, color)
                        .is_some_and(|path| chain.contains(path))
                };
                if usable {
                    set.hair.entry(style).or_default().insert(color);
                }
            }
            _ => {}
        }
    })?;
    let mut options = json!({});
    for ((race, sex), set) in choices {
        options[race.to_string()][sex.to_string()] = set
            .finish()
            .with_context(|| format!("WLK 种族 {race} 性别 {sex} 的外观不完整"))?;
    }
    Ok(options)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_values_keep_native_ids_and_drop_unrenderable_pairs() {
        let options = Choices {
            skins: Values::from([0, 3]),
            faces: BTreeMap::from([
                (0, Values::from([0, 3, 7])),
                (1, Values::from([0])),
                (4, Values::from([0, 3])),
            ]),
            hair: BTreeMap::from([(0, Values::from([0, 2])), (3, Values::from([0, 2, 4]))]),
            features: Values::from([0, 5]),
        }
        .finish()
        .unwrap();
        assert_eq!(options["skin"], json!([0, 3]));
        assert_eq!(options["face"], json!([0, 4]));
        assert_eq!(options["hair_style"], json!([0, 3]));
        assert_eq!(options["hair_color"], json!([0, 2]));
        assert_eq!(options["facial_hair"], json!([0, 5]));
    }

    #[test]
    fn missing_or_truncated_data_is_not_an_empty_picker() {
        assert!(Choices::default().finish().is_err());
        assert!(records::<10>(b"WDBC", |_, _| unreachable!()).is_err());
    }
}
