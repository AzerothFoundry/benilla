//! Companion's single-screen editor. Use the hall's exact dial values (not lengths)
//! and the native creation stage. A preview never contacts the game server.
use crate::{
    glue::{self, hit, rect, text, Art},
    guest::Hall,
    skin::{WowSkin, GOLD},
};
use bevy_egui::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, TextureId, Ui};
use serde_json::Value;
use std::path::Path;
const DIALS: [(&str, &str); 5] = [
    ("skin", "肤色"),
    ("face", "脸型"),
    ("hair_style", "发型"),
    ("hair_color", "发色"),
    ("facial_hair", "特征"),
];
pub(crate) const RACES: [&str; 12] = [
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
pub(crate) const JOBS: [&str; 12] = [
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
pub fn valid_options(v: &Value) -> bool {
    (1..=8).all(|i| {
        let race = &v[i.to_string()];
        race["classes"].as_array().is_some_and(|a| {
            !a.is_empty()
                && a.iter()
                    .all(|n| matches!(n.as_u64(), Some(1..=5 | 7..=9 | 11)))
        }) && ["0", "1"].iter().all(|sex| {
            DIALS.iter().all(|(k, _)| {
                race[*sex][*k].as_array().is_some_and(|a| {
                    !a.is_empty() && a.iter().all(|n| n.as_u64().is_some_and(|x| x < 256))
                })
            })
        })
    })
}
fn randomize(c: &mut Value, dials: &Value) {
    let mut bytes = [0u8; 5];
    if getrandom::fill(&mut bytes).is_ok() {
        for ((k, _), n) in DIALS.into_iter().zip(bytes) {
            let a = dials[k].as_array().unwrap();
            c[k] = a[n as usize * a.len() / 256].clone();
        }
    }
}
// Short, curated display names. No account identifiers or generated syllable chains.
fn names(c: &Value) -> [&'static str; 3] {
    match (c["race"].as_u64(), c["sex"] == 1) {
        (Some(1), false) => ["威廉", "托马斯", "奥斯汀"],
        (Some(1), true) => ["玛丽", "艾琳", "伊莎贝尔"],
        (Some(2), false) => ["格鲁克", "卡加", "莫格"],
        (Some(2), true) => ["格瑞塔", "卡雅", "杜拉"],
        (Some(3), false) => ["布伦", "麦格尼尔", "索恩"],
        (Some(3), true) => ["海尔加", "布瑞娜", "格瑞丝"],
        (Some(4), false) => ["达林", "赛兰", "塞洛恩"],
        (Some(4), true) => ["艾莉亚", "露娜", "达莉娅"],
        (Some(5), false) => ["塞缪尔", "维克多", "伊莱"],
        (Some(5), true) => ["伊薇", "克莱尔", "莉莉安"],
        (Some(6), false) => ["图拉", "卡鲁", "纳尔"],
        (Some(6), true) => ["玛拉", "纳拉", "塔拉"],
        (Some(7), false) => ["比利", "弗林", "温德尔"],
        (Some(7), true) => ["蒂莉", "贝蒂", "吉莉"],
        (_, false) => ["金扎", "赞加", "沃拉"],
        (_, true) => ["祖拉", "森雅", "米亚"],
    }
}

// CharacterCreate.xml is anchored to a 768-unit canvas. The scene and all of the
// controls scale together. Only original artwork mounted from local Data is used.
fn uv(x: f32, y: f32, w: f32, h: f32) -> Rect {
    rect(x / 256., y / 256., w / 256., h / 256.)
}
impl Art<'_> {
    fn icon(&self, ui: &Ui, r: Rect, kind: &str, src: Rect, label: &str, on: bool) -> bool {
        let response = hit(ui, r);
        let present = self.draw(ui, kind, r, src);
        if on || response.hovered() || !present {
            if !present {
                ui.painter().rect_filled(r, 4., Color32::BLACK);
            }
            ui.painter().rect_stroke(
                r.shrink(1.5),
                4.,
                (1.5, if on { GOLD } else { Color32::WHITE }),
                egui::StrokeKind::Inside,
            );
            text(
                ui,
                r.center_bottom() - vec2(0., 1.),
                Align2::CENTER_BOTTOM,
                label,
                if label.chars().count() > 3 { 12. } else { 15. },
                GOLD,
            );
        }
        response.on_hover_text(label).clicked()
    }
}
fn race_uv(id: usize, sex: usize, wrath: bool) -> Rect {
    if wrath {
        let cell = [0, 0, 11, 1, 3, 9, 8, 2, 10, 0, 12, 4][id] + 16 * sex;
        return rect((cell % 8) as f32 / 8., (cell / 8) as f32 / 4., 0.125, 0.25);
    }
    let i = [0, 0, 7, 1, 3, 5, 4, 2, 6][id] + 8 * sex;
    uv((i % 4 * 64) as f32, (i / 4 * 64) as f32, 64., 64.)
}
fn job_uv(id: usize) -> Rect {
    if id == 6 {
        return uv(64., 128., 63., 64.);
    }
    let (x, y, w, h) = crate::icon::class_rect(id as u8).unwrap_or((0, 0, 64, 64));
    uv(x as f32, y as f32, w as f32, h as f32)
}
const RACE: &str = "UI-CharacterCreate-Races";
const CLASS: &str = "UI-CharacterCreate-Classes";
pub(crate) fn left_panel(ui: &mut Ui, art: &Art, c: &mut Value, options: &Value) {
    let wrath = art.0.wrath;
    let size = if wrath { 45. } else { 48. };
    ui.painter().rect_filled(
        rect(25., if wrath { 60. } else { 78. }, 212., 675.),
        0.,
        Color32::from_black_alpha(125),
    );
    art.draw(
        ui,
        "UI-CharacterCreate-Background",
        rect(
            25.,
            if wrath { 60. } else { 74. },
            218.,
            if wrath { 700. } else { 680. },
        ),
        rect(0., 0., 1., 1.),
    );
    for (y, h, top, span) in [
        (74., 236., 0., 240.),
        (310., 240., 0., 240.),
        (550., 210., 46., 210.),
    ] {
        art.draw(
            ui,
            "UI-CharacterCreate-OuterBorder",
            rect(
                19.,
                if wrath { y - 14. } else { y },
                224.,
                if wrath && y == 550. { 228. } else { h },
            ),
            uv(0., top, 224., span),
        );
    }
    art.draw(
        ui,
        "UI-CharacterCreate-Banners",
        if wrath {
            rect(3., 120., 256., 500.)
        } else {
            rect(1., 134., 256., 259.)
        },
        rect(0., 0., 1., 1.),
    );
    if let Some(logo) = &art.0.selector_logo {
        ui.painter().image(
            logo.id(),
            rect(3., if wrath { -10. } else { 7. }, 256., 128.),
            rect(0., 0., 1., 1.),
            Color32::WHITE,
        );
    }
    let sex = c["sex"].as_u64().unwrap_or_default() as usize;
    for (x, title, ids) in [
        (61., "联盟", [1, 3, 4, 7, 11]),
        (155., "部落", [2, 5, 6, 8, 10]),
    ] {
        text(
            ui,
            pos2(x + 19., if wrath { 110. } else { 122. }),
            Align2::CENTER_CENTER,
            title,
            16.,
            GOLD,
        );
        for (row, id) in ids.into_iter().enumerate() {
            if id > 8 && (!wrath || options[id.to_string()].is_null()) {
                continue;
            }
            if art.icon(
                ui,
                rect(
                    if wrath { x + 2. } else { x },
                    if wrath {
                        128. + 50. * row as f32
                    } else {
                        142. + 53. * row as f32
                    },
                    size,
                    size,
                ),
                RACE,
                race_uv(id, sex, wrath),
                RACES[id],
                c["race"] == id,
            ) && c["race"] != id
            {
                c["race"] = id.into();
                let classes = &options[id.to_string()]["classes"];
                if !wrath || !classes.as_array().unwrap().contains(&c["class_id"]) {
                    c["class_id"] = classes[0].clone();
                }
                randomize(c, &options[id.to_string()][sex.to_string()]);
            }
        }
    }
    let race = c["race"].as_u64().unwrap() as usize;
    let group = &options[race.to_string()];
    for (i, label) in ["男性", "女性"].into_iter().enumerate() {
        if art.icon(
            ui,
            if wrath {
                rect(88. + i as f32 * 50., 388., 45., 45.)
            } else {
                rect(81. + i as f32 * 53., 377., 48., 48.)
            },
            "UI-CharacterCreate-Gender",
            rect(i as f32 * 0.5, 0., 0.5, 1.),
            label,
            sex == i,
        ) && sex != i
        {
            c["sex"] = i.into();
            randomize(c, &group[i.to_string()]);
        }
    }
    let list = group["classes"].as_array().unwrap();
    if !list.contains(&c["class_id"]) {
        c["class_id"] = list[0].clone()
    }
    for (n, v) in list.iter().enumerate() {
        let id = v.as_u64().unwrap() as usize;
        let r = if wrath {
            rect(
                36. + (n % 4) as f32 * 49.,
                463. + (n / 4) as f32 * 45.,
                45.,
                45.,
            )
        } else {
            rect(
                55. + (n % 3) as f32 * 52.,
                443. + (n / 3) as f32 * 48.,
                48.,
                48.,
            )
        };
        if art.icon(ui, r, CLASS, job_uv(id), JOBS[id], c["class_id"] == id) {
            c["class_id"] = v.clone()
        }
    }
    if wrath {
        text(
            ui,
            pos2(131., 447.),
            Align2::CENTER_CENTER,
            JOBS[c["class_id"].as_u64().unwrap() as usize],
            16.,
            GOLD,
        );
    }
    let dials = &group[c["sex"].to_string()];
    for (row, (key, label)) in DIALS.into_iter().enumerate() {
        let values = dials[key].as_array().unwrap();
        let mut i = values.iter().position(|v| v == &c[key]).unwrap_or(0);
        let label = match (row, race, c["sex"] == 1) {
            (2, 6, _) => "犄角形状",
            (3, 6, _) => "犄角颜色",
            (4, 8, _) => "獠牙",
            (4, 5, _) => "特征",
            (4, _, false) => "胡须",
            (4, 4, true) => "面纹",
            (4, 6, true) => "头发",
            (4, 7, true) => "耳环",
            (4, _, true) => "刺环",
            _ => label,
        };
        let y = if wrath { 563. } else { 554. } + row as f32 * 32.;
        for (x, w, u, span) in [
            (27., 25., 0., 25.),
            (52., 109., 25., 78.),
            (161., 25., 103., 25.),
        ] {
            art.draw(
                ui,
                "CharacterCreate-LabelFrame",
                rect(x, y - 16., w, 64.),
                rect(u / 128., 0., span / 128., 1.),
            );
        }
        text(
            ui,
            pos2(106., y + 14.),
            Align2::CENTER_CENTER,
            label,
            15.,
            Color32::WHITE,
        );
        for (x, dir, step) in [(169., "Left", values.len() - 1), (198., "Right", 1)] {
            let r = rect(x, y, 32., 32.);
            let response = hit(ui, r);
            let phase = if response.is_pointer_button_down_on() {
                "Down"
            } else {
                "Up"
            };
            art.draw(
                ui,
                &format!("Glue-{dir}Arrow-Button-{phase}"),
                r,
                rect(0., 0., 1., 1.),
            );
            if response
                .on_hover_text(format!("{}   {} / {}", label, i + 1, values.len()))
                .clicked()
            {
                i = (i + step) % values.len()
            }
        }
        c[key] = values[i].clone();
    }
    if art.button(
        ui,
        rect(77., if wrath { 724. } else { 719. }, 112., 30.),
        "随机选择",
        true,
    ) {
        randomize(c, dials)
    }
}

pub(crate) fn right_panels(ui: &mut Ui, art: &Art, c: &Value, w: f32) {
    let race = c["race"].as_u64().unwrap() as usize;
    let job = c["class_id"].as_u64().unwrap() as usize;
    let sex = c["sex"].as_u64().unwrap() as usize;
    let horde = matches!(race, 2 | 5 | 6 | 8 | 10);
    let stories = crate::heritage::story(race, job);
    let x = w - 260.;
    for (idx, (title, kind, src, y, h)) in [
        (
            if horde { "部落" } else { "联盟" },
            "UI-CharacterCreate-Factions",
            rect(if horde { 0.5 } else { 0. }, 0., 0.5, 1.),
            20.,
            160.,
        ),
        (
            RACES[race],
            RACE,
            race_uv(race, sex, art.0.wrath),
            190.,
            260.,
        ),
        (JOBS[job], CLASS, job_uv(job), 460., 210.),
    ]
    .into_iter()
    .enumerate()
    {
        let r = rect(x, y, 240., h);
        art.0.create_panel(ui, r, horde, false);
        let body = rect(x + 17., y + 10., 190., h - 24.);
        let key = ui.id().with(("lore", idx, title));
        let mut offset = ui.data_mut(|d| d.get_temp::<f32>(key).unwrap_or_default());
        if ui.rect_contains_pointer(r) {
            offset -= ui.input(|i| i.smooth_scroll_delta.y)
        }
        let mut lines = vec![];
        for para in stories[idx].lines() {
            let mut label = String::new();
            let accent = para.starts_with('-');
            for ch in para.chars() {
                let limit = if lines.is_empty() { 10 } else { 12 };
                if label.chars().count() >= limit && !"，。！、；".contains(ch) {
                    lines.push((std::mem::take(&mut label), accent));
                }
                label.push(ch);
            }
            lines.push((label, accent));
        }
        let max = (23. + lines.len() as f32 * 17. - body.height()).max(0.);
        for (side, dir) in [(0., -1.), (1., 1.)] {
            let a = rect(
                r.right() - 28.,
                r.top() + 8. + (r.height() - 36.) * side,
                20.,
                20.,
            );
            let enabled = if dir < 0. { offset > 0. } else { offset < max };
            if enabled {
                ui.painter()
                    .rect_filled(a, 3., Color32::from_black_alpha(185));
                ui.painter()
                    .rect_stroke(a, 3., (1., Color32::DARK_GRAY), egui::StrokeKind::Inside);
                let center = a.center();
                ui.painter().add(egui::Shape::convex_polygon(
                    vec![
                        center + vec2(-5., -3. * dir),
                        center + vec2(5., -3. * dir),
                        center + vec2(0., 4. * dir),
                    ],
                    GOLD,
                    egui::Stroke::NONE,
                ));
                if hit(ui, a).clicked() {
                    offset += dir * 68.
                }
            }
        }
        offset = offset.clamp(0., max);
        ui.data_mut(|d| d.insert_temp(key, offset));
        let clip = ui.clip_rect();
        ui.set_clip_rect(body);
        text(
            ui,
            body.min + vec2(33., -offset),
            Align2::LEFT_TOP,
            title,
            18.,
            GOLD,
        );
        for (i, (line, accent)) in lines.iter().enumerate() {
            let p = body.min + vec2(if i == 0 { 32. } else { 0. }, 20. + i as f32 * 17. - offset);
            text(
                ui,
                p,
                Align2::LEFT_TOP,
                line,
                15.,
                if *accent { GOLD } else { Color32::WHITE },
            );
        }
        ui.set_clip_rect(clip);
        art.draw(ui, kind, rect(x - 3., y - 8., 48., 48.), src);
    }
}

pub fn show(
    ui: &mut Ui,
    hall: &mut Hall,
    path: &Path,
    skin: &Option<WowSkin>,
    selector: Option<&mut benilla_app::companion_renderer::CompanionSelectorBackground>,
    scene: Option<TextureId>,
) -> bool {
    let canvas = ui.max_rect().expand(24.);
    let w = canvas.width();
    ui.set_clip_rect(canvas);
    let Some(skin) = skin else {
        ui.label("无法加载创建角色界面，请检查本机 Data 资源。");
        return ui.button("返回").clicked();
    };
    let art = Art(skin);
    let busy = hall.busy() || hall.arriving.is_some();
    let arrows = glue::rotation_buttons(ui, pos2(237., 718.));
    let turn = glue::turn(&arrows);
    if let Some(sel) = selector {
        crate::preview::creator_stage(ui, canvas, scene, sel, &hall.character, turn)
    }
    glue::paint_rotation(ui, &art, &arrows);
    if !hall.options.is_null() {
        let mut display = hall.character.clone();
        left_panel(ui, &art, &mut display, &hall.options);
        if !hall.locked && !busy {
            hall.character = display
        }
        right_panels(ui, &art, &hall.character, w);
    }
    let mid = w / 2. + 8.;
    let input = rect(mid - 78., 678., 156., 40.);
    skin.create_panel(ui, input, false, true);
    text(
        ui,
        pos2(mid, 668.),
        Align2::CENTER_CENTER,
        "名字",
        18.,
        GOLD,
    );
    let mut name = hall.character["name"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let editable = !hall.locked && !busy;
    ui.spacing_mut().text_edit_width = 128.;
    let response = ui.put(
        input.shrink2(vec2(14., 8.)),
        egui::TextEdit::singleline(&mut name)
            .font(FontId::proportional(17.))
            .char_limit(12)
            .frame(false)
            .interactive(editable)
            .text_color(Color32::WHITE),
    );
    if editable {
        hall.character["name"] = name.into();
        if !response.has_focus() && !ui.ctx().wants_keyboard_input() {
            response.request_focus()
        }
        response.context_menu(|ui| {
            for label in names(&hall.character) {
                if ui.button(label).clicked() {
                    hall.character["name"] = label.into();
                    ui.close();
                }
            }
        });
    }
    let retry = hall.options.is_null();
    let label = if busy {
        "请稍候"
    } else if retry {
        "重试加载"
    } else if hall.locked {
        "恢复创建"
    } else {
        "同意"
    };
    let submit = art.button(ui, rect(w - 190., 678., 160., 35.), label, !busy);
    if !busy && (submit || ui.input(|i| i.key_pressed(egui::Key::Enter)) && response.lost_focus()) {
        if retry {
            hall.open(path)
        } else {
            hall.create(path)
        }
    }
    let back = art.button(
        ui,
        rect(w - 170., 718., 120., 30.),
        "后退",
        !hall.creating(),
    ) || (!hall.creating() && ui.input(|i| i.key_pressed(egui::Key::Escape)));
    let msg = if !hall.error.is_empty() {
        hall.error.as_str()
    } else if retry {
        "正在连接月影大厅…"
    } else if hall.locked && !busy {
        "恢复上次未完成的建角请求"
    } else {
        ""
    };
    if !msg.is_empty() {
        let r = rect(mid - 282., 613., 564., 38.);
        ui.painter()
            .rect_filled(r, 4., Color32::from_black_alpha(210));
        text(ui, r.center(), Align2::CENTER_CENTER, msg, 16., GOLD);
    }
    if let Some((_, at)) = &hall.arriving {
        let t = (at.elapsed().as_secs_f32() / 0.65).min(1.);
        ui.painter()
            .rect_filled(canvas, 0., Color32::from_black_alpha((230. * t) as u8));
        text(
            ui,
            canvas.center(),
            Align2::CENTER_CENTER,
            "旅伴已就绪",
            26.,
            GOLD,
        );
        ui.ctx().request_repaint();
    }
    back
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrath_atlas_keeps_both_genders_and_the_death_knight_distinct() {
        for sex in 0..=1 {
            for race in 1..=8 {
                let classic = race_uv(race, sex, false);
                let wrath = race_uv(race, sex, true);
                assert_eq!(classic.left(), 2. * wrath.left());
                assert_eq!(classic.top(), wrath.top());
            }
            assert_eq!(
                race_uv(10, sex, true),
                rect(0.5, 0.25 + sex as f32 * 0.5, 0.125, 0.25)
            );
            assert_eq!(
                race_uv(11, sex, true),
                rect(0.5, sex as f32 * 0.5, 0.125, 0.25)
            );
        }
        assert_eq!(job_uv(6), uv(64., 128., 63., 64.));
    }

    #[test]
    fn creation_icons_dials_and_name_use_native_hit_targets() {
        let data = benilla_formats::wow_data_or_skip!();
        let ctx = egui::Context::default();
        let skin = Some(WowSkin::load(Path::new(&data), &ctx).unwrap());
        skin.as_ref().unwrap().apply(&ctx);
        let mut hall = Hall::default();
        hall.character = crate::guest::initial();
        hall.options = serde_json::json!({});
        for i in 1..=8 {
            let mut group = serde_json::json!({"classes":[1,4,5]});
            for sex in ["0", "1"] {
                group[sex] = serde_json::json!({});
                for (key, _) in DIALS {
                    group[sex][key] = serde_json::json!([0, 3, 5]);
                }
            }
            hall.options[i.to_string()] = group;
        }
        assert!(valid_options(&hall.options));
        let render = |h: &mut Hall, events| {
            let mut back = false;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(rect(0., 0., 1365., 768.)),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE.inner_margin(24))
                        .show(ctx, |ui| {
                            back = show(ui, h, Path::new("unused"), &skin, None, None);
                        });
                },
            );
            back
        };
        let click = |h: &mut Hall, x, y| {
            let pos = pos2(x, y);
            render(h, vec![egui::Event::PointerMoved(pos)]);
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            render(h, vec![button(true)]);
            render(h, vec![button(false)])
        };
        render(&mut hall, vec![]);
        click(&mut hall, 84., 163.);
        assert_eq!(hall.character["race"], 1);
        click(&mut hall, 105., 401.);
        assert_eq!(hall.character["sex"], 0);
        click(&mut hall, 131., 467.);
        assert_eq!(hall.character["class_id"], 4);
        let before = hall.character["skin"].clone();
        click(&mut hall, 213., 569.);
        assert_ne!(before, hall.character["skin"]);
        click(&mut hall, 184., 569.);
        assert_eq!(before, hall.character["skin"]);
        click(&mut hall, 682., 697.);
        render(&mut hall, vec![egui::Event::Text("艾琳".into())]);
        assert_eq!(hall.character["name"], "艾琳");
        assert!(click(&mut hall, 1255., 732.));
    }
}
