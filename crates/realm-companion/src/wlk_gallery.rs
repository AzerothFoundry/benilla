//! Offline Wrath fitting room. No connection, login, or server-side character.
use crate::{
    glue::{self, rect, text, Art},
    skin::{WowSkin, GOLD},
};
use anyhow::{ensure, Context, Result};
use bevy_egui::egui::{self, pos2, Align2, Color32};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;

const RACES: [&str; 12] = [
    "",
    "人类",
    "兽人",
    "矮人",
    "暗夜精灵",
    "亡灵",
    "牛头人",
    "侏儒",
    "巨魔",
    "",
    "血精灵",
    "德莱尼",
];
const JOBS: [&str; 12] = [
    "",
    "战士",
    "圣骑士",
    "猎人",
    "潜行者",
    "牧师",
    "死亡骑士",
    "萨满祭司",
    "法师",
    "术士",
    "",
    "德鲁伊",
];
fn allowed(race: u8, job: u8) -> bool {
    match race {
        1 => matches!(job, 1 | 2 | 4 | 5 | 6 | 8 | 9),
        2 => matches!(job, 1 | 3 | 4 | 6 | 7 | 9),
        3 => matches!(job, 1..=6),
        4 => matches!(job, 1 | 3..=6 | 11),
        5 => matches!(job, 1 | 4..=6 | 8 | 9),
        6 => matches!(job, 1 | 3 | 6 | 7 | 11),
        7 => matches!(job, 1 | 4 | 6 | 8 | 9),
        8 => matches!(job, 1 | 3..=8),
        10 => matches!(job, 2..=6 | 8 | 9),
        11 => matches!(job, 1..=3 | 5..=8),
        _ => false,
    }
}
fn slot(inv: u8) -> Option<u8> {
    Some(match inv {
        1 => 0,
        3 => 2,
        4 => 3,
        5 | 20 => 4,
        6 => 5,
        7 => 6,
        8 => 7,
        9 => 8,
        10 => 9,
        16 => 14,
        13 | 17 | 21 => 15,
        14 | 22 | 23 => 16,
        15 | 25 | 26 => 17,
        19 => 18,
        _ => return None,
    })
}
#[derive(Serialize, Deserialize)]
struct Item {
    slot: u8,
    display_id: u32,
    inventory_type: u8,
}
#[derive(Serialize, Deserialize)]
struct Outfit {
    race: u8,
    sex: u8,
    job: u8,
    equipment: Vec<Item>,
}
fn word(bytes: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap())
}
pub fn outfits(bytes: &[u8]) -> Result<Vec<u8>> {
    ensure!(
        bytes.len() >= 20
            && &bytes[..4] == b"WDBC"
            && word(bytes, 8) == 77
            && word(bytes, 12) == 296,
        "需要 WLK 的 CharStartOutfit.dbc"
    );
    let count = word(bytes, 4) as usize;
    ensure!(
        count <= 4096 && bytes.len() == 20 + count * 296 + word(bytes, 16) as usize,
        "初装表长度错误"
    );
    let mut rows = Vec::new();
    for row in bytes[20..20 + count * 296].as_chunks::<296>().0 {
        let (race, job, sex) = (row[4], row[5], row[6]);
        if sex > 1 || !allowed(race, job) {
            continue;
        }
        let mut equipment = Vec::new();
        for i in 0..24 {
            let id = word(row, 8 + i * 4);
            let display_id = word(row, 104 + i * 4);
            let Ok(inventory_type) = u8::try_from(word(row, 200 + i * 4)) else {
                continue;
            };
            let Some(slot) = slot(inventory_type) else {
                continue;
            };
            if (id as i32) > 0 && (display_id as i32) > 0 {
                equipment.push(Item {
                    slot,
                    display_id,
                    inventory_type,
                });
            }
        }
        if !equipment.is_empty() {
            rows.push(Outfit {
                race,
                sex,
                job,
                equipment,
            })
        }
    }
    ensure!(!rows.is_empty(), "没有可试穿的 WLK 初装");
    Ok(serde_json::to_vec(&rows)?)
}

#[derive(Default)]
pub struct Gallery {
    rows: Vec<Outfit>,
    index: usize,
    options: Value,
    character: Value,
    name: String,
    hide_helm: bool,
    hide_cloak: bool,
}
impl Gallery {
    pub fn load(data: &Path) -> Result<Self> {
        let chain = benilla_formats::Chain::open(data)?;
        let bytes = chain.read(r"companion\outfits.json")?;
        let rows: Vec<Outfit> = serde_json::from_slice(&bytes)?;
        ensure!(
            rows.iter().all(|r| allowed(r.race, r.job) && r.sex < 2),
            "试穿数据版本不兼容"
        );
        ensure!(
            chain.contains(r"companion\wrath\UI-CharacterCreate-Races.blp"),
            "请重新提取 WLK 建角素材"
        );
        let mut options = crate::wlk_options::load(data)?;
        for race in [1u8, 2, 3, 4, 5, 6, 7, 8, 10, 11] {
            let jobs: Vec<u8> = [1, 2, 3, 4, 5, 7, 8, 9, 11, 6]
                .into_iter()
                .filter(|&job| allowed(race, job))
                .collect();
            for &job in &jobs {
                for sex in 0..=1 {
                    ensure!(
                        rows.iter()
                            .any(|r| (r.race, r.sex, r.job) == (race, sex, job)),
                        "缺少 WLK 初装 {race}/{sex}/{job}"
                    );
                }
            }
            options[race.to_string()]["classes"] = json!(jobs);
        }
        let mut gallery = Self {
            options,
            rows,
            ..Self::default()
        };
        gallery.select(10, 1, 6)?;
        Ok(gallery)
    }
    pub fn select(&mut self, race: u8, sex: u8, job: u8) -> Result<()> {
        self.index = self
            .rows
            .iter()
            .position(|r| (r.race, r.sex, r.job) == (race, sex, job))
            .context("该种族与职业没有可用初装")?;
        self.character = json!({"race":race,"sex":sex,"class_id":job,"_wrath_gallery":true});
        for key in ["skin", "face", "hair_style", "hair_color", "facial_hair"] {
            self.character[key] = self.options[race.to_string()][sex.to_string()][key][0]
                .as_u64()
                .unwrap_or_default()
                .into();
        }
        Ok(())
    }
    pub fn frame(&self) -> Value {
        let Some(row) = self.rows.get(self.index) else {
            return Value::Null;
        };
        let (race, sex, job) = (row.race, row.sex, row.job);
        let display = [
            [0, 0],
            [49, 50],
            [51, 52],
            [53, 54],
            [55, 56],
            [57, 58],
            [59, 60],
            [1563, 1564],
            [1478, 1479],
            [0, 0],
            [15476, 15475],
            [16125, 16126],
        ][race as usize][sex as usize];
        let mut appearance = self.character.clone();
        appearance["display_id"] = display.into();
        appearance["native_display_id"] = display.into();
        appearance["equipment"] = json!(row.equipment);
        appearance["hide_helm"] = self.hide_helm.into();
        appearance["hide_cloak"] = self.hide_cloak.into();
        let name = if self.name.trim().is_empty() {
            format!("{}{}", RACES[race as usize], JOBS[job as usize])
        } else {
            self.name.trim().to_owned()
        };
        json!({"connected":false,"_local_preview":true,"character":name,"class":job,
        "appearance":appearance,
        "animation":{"sleeping":false,"moving":false,"stand_state":0,"dead":false,"mounted":false,"auras":[]}})
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        skin: &Option<WowSkin>,
        selector: Option<&mut benilla_app::companion_renderer::CompanionSelectorBackground>,
        scene: Option<egui::TextureId>,
    ) -> Option<bool> {
        let Some(skin) = skin else {
            return ui.button("后退").clicked().then_some(false);
        };
        let canvas = ui.max_rect().expand(24.);
        ui.set_clip_rect(canvas);
        let w = canvas.width();
        let art = Art(skin);
        let arrows = glue::rotation_buttons(ui, pos2(237., 718.));
        if let Some(sel) = selector {
            crate::preview::creator_stage(
                ui,
                canvas,
                scene,
                sel,
                &self.frame()["appearance"],
                glue::turn(&arrows),
            );
        }
        glue::paint_rotation(ui, &art, &arrows);
        crate::creator::left_panel(ui, &art, &mut self.character, &self.options);
        let c = &self.character;
        self.index = self
            .rows
            .iter()
            .position(|r| c["race"] == r.race && c["sex"] == r.sex && c["class_id"] == r.job)?;
        crate::creator::right_panels(ui, &art, c, w);
        let mid = w / 2. + 8.;
        text(
            ui,
            pos2(mid, 668.),
            Align2::CENTER_CENTER,
            "名字",
            18.,
            GOLD,
        );
        let input = rect(mid - 78., 678., 156., 40.);
        skin.create_panel(ui, input, false, true);
        ui.put(
            input.shrink2(egui::vec2(14., 8.)),
            egui::TextEdit::singleline(&mut self.name)
                .hint_text("可选")
                .char_limit(12)
                .frame(false)
                .text_color(Color32::WHITE),
        );
        text(
            ui,
            pos2(mid, 738.),
            Align2::CENTER_CENTER,
            "仅在本机展示，不会创建月影大厅角色",
            15.,
            GOLD,
        );
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(rect(335., 723., 238., 38.)),
            |ui| {
                ui.horizontal(|ui| {
                    skin.checkbox(ui, &mut self.hide_helm, "隐藏头盔");
                    skin.checkbox(ui, &mut self.hide_cloak, "隐藏披风");
                });
            },
        );
        if art.confirm(
            ui,
            rect(w - 190., 678., 160., 35.),
            "在桌面展示",
            true,
            c["class_id"] == 6,
        ) {
            return Some(true);
        }
        if art.button(ui, rect(w - 170., 718., 120., 30.), "后退", true)
            || ui.input(|i| i.key_pressed(egui::Key::Escape))
        {
            return Some(false);
        }
        None
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Vec<u8> {
        let mut b = vec![0; 20 + 3 * 296 + 1];
        b[..4].copy_from_slice(b"WDBC");
        for (i, v) in [3u32, 77, 296, 1].into_iter().enumerate() {
            b[4 + i * 4..8 + i * 4].copy_from_slice(&v.to_le_bytes());
        }
        for (i, (race, job, sex)) in [(10, 6, 1), (11, 7, 0), (3, 8, 0)].into_iter().enumerate() {
            let r = &mut b[20 + i * 296..];
            r[4..7].copy_from_slice(&[race, job, sex]);
            for (j, inv) in [1u32, 16, 18, 0].into_iter().enumerate() {
                r[8 + j * 4..12 + j * 4].copy_from_slice(&(1 + j as u32).to_le_bytes());
                r[104 + j * 4..108 + j * 4].copy_from_slice(&(100 + j as u32).to_le_bytes());
                r[200 + j * 4..204 + j * 4].copy_from_slice(&inv.to_le_bytes());
            }
        }
        b
    }
    #[test]
    fn gallery_is_offline_and_excludes_bags_and_unplayable_combinations() {
        let rows = serde_json::from_slice(&outfits(&sample()).unwrap()).unwrap();
        let mut g = Gallery {
            rows,
            ..Default::default()
        };
        assert_eq!(g.rows.len(), 2);
        g.select(10, 1, 6).unwrap();
        g.hide_helm = true;
        let f = g.frame();
        assert_eq!(f["connected"], false);
        assert_eq!(f["class"], 6);
        let a = &f["appearance"];
        assert_eq!(a["display_id"], 15475);
        assert_eq!(a["hide_helm"], true);
        assert_eq!(a["equipment"].as_array().unwrap().len(), 2);
        assert_eq!(a["equipment"][1]["slot"], 14);
        assert_eq!(a["equipment"][1]["display_id"], 101);
        assert!(g.select(3, 0, 8).is_err());
        assert_eq!(g.frame(), f);
        g.select(11, 0, 7).unwrap();
        assert_eq!(g.frame()["appearance"]["display_id"], 16125);
    }
    #[test]
    fn outfits_reject_truncated_and_non_wrath_tables() {
        let mut bytes = sample();
        assert!(outfits(&bytes[..19]).is_err());
        assert!(outfits(&bytes[..bytes.len() - 1]).is_err());
        bytes[12..16].copy_from_slice(&152u32.to_le_bytes());
        assert!(outfits(&bytes).is_err());
    }
}
