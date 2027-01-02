//! CharacterSelect.xml anchors on the same logical canvas as the creator.
//! The hall owns the roster. The desktop only changes the active connection on Enter.
use super::Action;
use crate::{
    glue::{self, rect, text, Art},
    names::NameResolver,
    settings::{cache_identity, Settings},
    skin::{WowSkin, GOLD},
    UiState,
};
use benilla_app::companion_renderer::CompanionSelectorBackground;
use bevy_egui::egui::{self, pos2, vec2, Align2, Color32, Rect, TextureId, Ui};
use serde_json::Value;

const PITCH: f32 = 57.;
const ROWS: usize = 9;

struct Layout {
    panel: Rect,
    rows: Rect,
    login: Rect,
    create: Rect,
    enter: Rect,
    back: Rect,
    manage: Rect,
    settings: Rect,
}
impl Layout {
    fn new(canvas: Rect) -> Self {
        let right = canvas.right();
        let bottom = canvas.bottom();
        let panel = rect(right - 265., canvas.top() + 15., 260., 642.);
        Self {
            panel,
            rows: rect(
                panel.left() + 4.,
                panel.top() + 65.,
                256.,
                PITCH * ROWS as f32,
            ),
            login: rect(panel.center().x - 55., panel.top() + 23., 110., 33.),
            create: rect(panel.center().x - 62.5, panel.bottom() - 60., 125., 45.),
            enter: rect(canvas.center().x - 100., bottom - 90., 200., 60.),
            back: rect(right - 130., bottom - 60., 100., 35.),
            manage: rect(right - 295., bottom - 60., 165., 35.),
            settings: rect(canvas.left() + 30., bottom - 60., 100., 35.),
        }
    }
}
fn keyboard(ui: &Ui, settings: &mut Settings) -> Option<Action> {
    if ui.ctx().wants_keyboard_input() {
        return None;
    }
    use egui::Key::*;
    let key = |k| ui.input(|i| i.key_pressed(k));
    if key(Escape) {
        return Some(Action::Close);
    }
    let count = settings.connections.len();
    if count == 0 {
        return None;
    }
    let forward = key(ArrowDown) || key(ArrowRight);
    if forward || key(ArrowUp) || key(ArrowLeft) {
        let selected = settings
            .connections
            .iter()
            .position(|c| Some(&c.id) == settings.selected_connection_id.as_ref());
        let next = match (selected, forward) {
            (None, true) => 0,
            (None, false) => count - 1,
            (Some(i), true) => (i + 1) % count,
            (Some(i), false) => (i + count - 1) % count,
        };
        let id = settings.connections[next].id.clone();
        let _ = settings.select_connection(&id);
    }
    if key(Enter) {
        return settings.selected_connection_id.clone().map(Action::Enter);
    }
    None
}

fn appearance(ui: &Ui, state: &UiState, resolver: &mut NameResolver) -> Value {
    let Some(c) = state.draft.active_connection() else {
        return Value::Null;
    };
    let live = &resolver
        .profile(&state.path, &c.id, &c.status_url)
        .appearance;
    if live.is_object() {
        return live.clone();
    }
    let id = cache_identity(&c.id, &c.status_url);
    let key = ui.id().with(("roster-fallback", &id));
    ui.data_mut(|d| {
        if let Some(v) = d.get_temp::<Value>(key) {
            return v;
        }
        let v = Settings::load_cached_appearance_for(&state.path, &id)
            .ok()
            .flatten()
            .map(|a| a.appearance)
            .unwrap_or_default();
        d.insert_temp(key, v.clone());
        v
    })
}

fn list(
    ui: &mut Ui,
    state: &mut UiState,
    resolver: &mut NameResolver,
    skin: &WowSkin,
    rows: Rect,
) -> Option<Action> {
    let mut action = None;
    let selected = state.draft.selected_connection_id.clone();
    let key = ui.id().with("roster-scroll-selection");
    let follow = ui.data_mut(|d| {
        let last = d.get_temp::<Option<String>>(key);
        if last.as_ref() == Some(&selected) {
            false
        } else {
            d.insert_temp(key, selected.clone());
            true
        }
    });
    let mut clicked = None;
    ui.scope_builder(egui::UiBuilder::new().max_rect(rows), |ui| {
        ui.spacing_mut().item_spacing.y = 2.;
        ui.spacing_mut().scroll.bar_width = 10.;
        egui::ScrollArea::vertical()
            .id_salt("native-character-list")
            .max_height(rows.height())
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for c in &state.draft.connections {
                    resolver.request(&c.id, &c.status_url);
                    let profile = resolver.profile(&state.path, &c.id, &c.status_url);
                    let name = state.cached_names.get(&c.id).unwrap_or(&c.name);
                    let active = selected.as_ref() == Some(&c.id);
                    let location = profile.location.as_deref().unwrap_or("地区未知");
                    let response =
                        skin.character_row(ui, name, &profile.description(), location, active);
                    if active && follow {
                        response.scroll_to_me(None)
                    }
                    if response.clicked() || response.double_clicked() {
                        clicked = Some(c.id.clone())
                    }
                    // egui counts consecutive clicks by time even when they hit
                    // different widgets. Do not activate a newly highlighted row.
                    if active && response.double_clicked() {
                        action = Some(Action::Enter(c.id.clone()))
                    }
                    if response.hovered() {
                        let binding = state.hall.binding(&state.path, &c.status_url).label();
                        let detail = profile
                            .activity
                            .as_deref()
                            .map_or_else(|| binding.to_string(), |a| format!("{binding} · {a}"));
                        response.on_hover_text(format!("{name}    {location}\n{detail}"));
                    }
                }
            });
    });
    if let Some(id) = clicked {
        let _ = state.draft.select_connection(&id);
    }
    action
}

/// The desktop substitutes login, connection management and settings for
/// realm switching, destructive deletion and the game's addon manager.
pub(super) fn show(
    ui: &mut Ui,
    state: &mut UiState,
    skin: &Option<WowSkin>,
    resolver: &mut NameResolver,
    selector: Option<&mut CompanionSelectorBackground>,
    scene: Option<TextureId>,
) -> Option<Action> {
    let mut action = keyboard(ui, &mut state.draft);
    let Some(skin) = skin else {
        // An incomplete skin must not lock users out of existing connections.
        let mut selected = state.draft.selected_connection_id.clone();
        egui::ScrollArea::vertical()
            .max_height(480.)
            .show(ui, |ui| {
                for c in &state.draft.connections {
                    let on = selected.as_ref() == Some(&c.id);
                    let row =
                        ui.selectable_label(on, state.cached_names.get(&c.id).unwrap_or(&c.name));
                    if on && row.double_clicked() {
                        action = Some(Action::Enter(c.id.clone()))
                    }
                    if row.clicked() {
                        selected = Some(c.id.clone())
                    }
                }
            });
        if let Some(id) = selected {
            if state.draft.selected_connection_id.as_ref() != Some(&id) {
                let _ = state.draft.select_connection(&id);
            }
            if ui.button("进入角色").clicked() {
                action = Some(Action::Enter(id))
            }
        }
        if ui.button("桌宠设置").clicked() {
            action = Some(Action::Preferences)
        }
        if ui.button("管理角色").clicked() {
            action = Some(Action::Manage)
        }
        if ui.button("返回").clicked() {
            action = Some(Action::Close)
        }
        return action;
    };
    let canvas = ui.max_rect().expand(24.);
    ui.set_clip_rect(canvas);
    let l = Layout::new(canvas);
    let art = Art(skin);
    let empty = state.draft.connections.is_empty();
    let look = appearance(ui, state, resolver);
    let arrows = glue::rotation_buttons(ui, pos2(canvas.center().x - 40., canvas.bottom() - 49.));
    let turn = glue::turn(&arrows);
    if let Some(sel) = selector {
        sel.race = look["race"].as_u64().and_then(|v| v.try_into().ok());
        crate::preview::roster_stage(ui, canvas, scene, sel, &look, turn);
    }
    if let Some(logo) = &skin.selector_logo {
        ui.painter().image(
            logo.id(),
            Rect::from_min_size(canvas.min + vec2(3., 7.), vec2(256., 128.)),
            rect(0., 0., 1., 1.),
            Color32::WHITE,
        );
    }
    skin.paint_selector(ui, l.panel);
    text(
        ui,
        l.panel.center_top() + vec2(0., 16.5),
        Align2::CENTER_CENTER,
        "月影大厅 · 经典旧世",
        18.,
        Color32::from_gray(166),
    );
    if art.button(ui, l.login, "登录大厅", true) {
        if let Err(e) = crate::guest::browse("") {
            state.message = e
        }
    }
    if empty {
        text(
            ui,
            l.rows.center_top() + vec2(0., 32.),
            Align2::CENTER_CENTER,
            "还没有角色",
            17.,
            GOLD,
        );
        text(
            ui,
            l.rows.center_top() + vec2(0., 62.),
            Align2::CENTER_CENTER,
            "无需注册即可创建旅伴",
            15.,
            Color32::WHITE,
        );
    } else if let Some(a) = list(ui, state, resolver, skin, l.rows) {
        action = Some(a)
    }
    if art.button(ui, l.create, "创建新角色", true) {
        action = Some(Action::Create)
    }
    if let Some(c) = state.draft.active_connection() {
        let name = state.cached_names.get(&c.id).unwrap_or(&c.name);
        text(
            ui,
            canvas.center_bottom() - vec2(0., 100.),
            Align2::CENTER_BOTTOM,
            name,
            22.,
            GOLD,
        );
        let binding = state.hall.binding(&state.path, &c.status_url).label();
        let activity = resolver
            .profile(&state.path, &c.id, &c.status_url)
            .activity
            .as_deref();
        let msg = match activity {
            Some(a) => format!("{binding}   ·   {a}"),
            None => binding.to_string(),
        };
        let panel = rect(canvas.left() + 3., canvas.top() + 120., 252., 42.);
        skin.paint_selector(ui, panel);
        let clipped = ui.clip_rect();
        ui.set_clip_rect(panel.shrink(6.));
        text(ui, panel.center(), Align2::CENTER_CENTER, &msg, 14., GOLD);
        ui.set_clip_rect(clipped);
    }
    if art.button(
        ui,
        l.enter,
        "进入角色",
        state.draft.active_connection().is_some(),
    ) {
        action = state
            .draft
            .selected_connection_id
            .clone()
            .map(Action::Enter);
    }
    if !empty {
        glue::paint_rotation(ui, &art, &arrows)
    }
    if art.button(
        ui,
        rect(canvas.left() + 145., canvas.bottom() - 60., 155., 35.),
        "选择服务器",
        true,
    ) {
        action = Some(Action::Realms)
    }
    if art.button(ui, l.settings, "设置", true) {
        action = Some(Action::Preferences)
    }
    if art.button(
        ui,
        l.manage,
        if empty {
            "导入已有角色"
        } else {
            "管理角色"
        },
        true,
    ) {
        action = Some(if empty {
            Action::Import
        } else {
            Action::Manage
        })
    }
    if art.button(
        ui,
        l.back,
        if state.active_url.is_empty() {
            "退出"
        } else {
            "后退"
        },
        true,
    ) {
        action = Some(Action::Close)
    }
    action
}

pub(super) fn realms(
    ui: &mut Ui,
    state: &UiState,
    skin: &Option<crate::skin::WowSkin>,
    selector: Option<&mut benilla_app::companion_renderer::CompanionSelectorBackground>,
    scene: Option<egui::TextureId>,
) -> Option<Action> {
    let Some(skin) = skin else {
        return Some(Action::Preferences);
    };
    let canvas = ui.max_rect().expand(24.);
    ui.set_clip_rect(canvas);
    if let Some(sel) = selector {
        sel.race = None;
        crate::preview::roster_stage(ui, canvas, scene, sel, &serde_json::Value::Null, 0.);
    }
    let art = Art(skin);
    let panel = Rect::from_center_size(canvas.center(), vec2(500., 280.));
    ui.painter()
        .rect_filled(panel.shrink(4.), 3., Color32::from_black_alpha(190));
    skin.paint_selector(ui, panel);
    let at = panel.min;
    text(
        ui,
        at + vec2(250., 36.),
        Align2::CENTER_CENTER,
        "选择服务器",
        24.,
        GOLD,
    );
    let ready = state.gallery.is_some();
    for (row, name, status, action) in [
        (0., "经典旧世", "月影大厅 · 在线角色", Action::CancelRoles),
        (
            1.,
            "巫妖王之怒",
            if ready {
                "本地预览 · 不存档"
            } else {
                "本地预览 · 需提取资源"
            },
            Action::Gallery,
        ),
    ] {
        let y = at.y + 70. + row * 67.;
        if art.button(ui, rect(at.x + 35., y, 193., 48.), name, true) {
            return Some(action);
        }
        text(
            ui,
            pos2(at.x + 252., y + 22.),
            Align2::LEFT_CENTER,
            status,
            16.,
            Color32::WHITE,
        );
    }
    if art.button(
        ui,
        rect(at.x + 178., at.y + 217., 144., 38.),
        if state.active_url.is_empty() {
            "退出"
        } else {
            "返回桌面"
        },
        true,
    ) || ui.input(|i| i.key_pressed(egui::Key::Escape))
    {
        return Some(Action::Close);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Connection;
    use egui::{Event, Key, PointerButton};

    #[test]
    fn stock_anchors_leave_the_stage_and_footer_clear() {
        let canvas = rect(0., 0., 1365., 768.);
        let l = Layout::new(canvas);
        assert_eq!(l.panel, rect(1100., 15., 260., 642.));
        assert_eq!(l.rows.left() + 20., 1124.);
        assert_eq!(l.rows.top(), 80.);
        assert_eq!(l.enter, rect(582.5, 678., 200., 60.));
        assert!(l.login.bottom() < l.rows.top() && l.rows.bottom() < l.create.top());
        assert!(l.panel.contains_rect(l.rows) && l.panel.contains_rect(l.create));
        assert!(l.manage.right() <= l.back.left() && l.panel.bottom() < l.manage.top());
        assert!(canvas.contains_rect(l.back) && canvas.contains_rect(l.settings));
    }

    #[test]
    fn missing_art_still_allows_entry() {
        let ctx = egui::Context::default();
        let mut state = UiState::default();
        let mut resolver = NameResolver::default();
        let mut entered = false;
        let _ = ctx.run(
            egui::RawInput {
                events: vec![Event::Key {
                    key: Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                }],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    entered = matches!(
                        show(ui, &mut state, &None, &mut resolver, None, None),
                        Some(Action::Enter(_))
                    );
                });
            },
        );
        assert!(entered);
    }

    #[test]
    fn selection_is_local_until_activation_and_preserves_all_actions() {
        let data = benilla_formats::wow_data_or_skip!();
        let ctx = egui::Context::default();
        let skin = WowSkin::load(std::path::Path::new(&data), &ctx).unwrap();
        skin.apply(&ctx);
        let skin = Some(skin);
        let mut resolver = NameResolver::default();
        let mut state = UiState::default();
        state.draft.connections.clear();
        state.draft.selected_connection_id = None;
        let mut t = 0.;
        let mut frame = |s: &mut UiState, events: Vec<Event>| {
            t += 0.04;
            let mut action = None;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(rect(0., 0., 1365., 768.)),
                    time: Some(t),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE.inner_margin(24))
                        .show(ctx, |ui| {
                            action = show(ui, s, &skin, &mut resolver, None, None);
                        });
                },
            );
            action
        };
        let click = |x, y| {
            let pos = pos2(x, y);
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            vec![Event::PointerMoved(pos), button(true), button(false)]
        };
        let key = |key| {
            vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }]
        };
        frame(&mut state, vec![]);
        assert!(frame(&mut state, click(682., 704.)).is_none());
        assert!(matches!(
            frame(&mut state, click(1152., 725.)),
            Some(Action::Import)
        ));
        assert!(matches!(
            frame(&mut state, click(1230., 620.)),
            Some(Action::Create)
        ));
        assert!(matches!(
            frame(&mut state, click(80., 725.)),
            Some(Action::Preferences)
        ));
        // Non-URL test sources never cause a network request.
        state.draft.connections = (0..12)
            .map(|i| Connection {
                id: i.to_string(),
                name: "艾琳".into(),
                status_url: String::new(),
            })
            .collect();
        state.draft.select_connection("0").unwrap();
        // Let the preceding toolbar clicks expire before the double-click.
        for _ in 0..17 {
            frame(&mut state, vec![]);
        }
        assert!(frame(&mut state, click(1180., 158.)).is_none());
        assert_eq!(state.draft.selected_connection_id.as_deref(), Some("1"));
        assert!(matches!(frame(&mut state,click(1180.,158.)),Some(Action::Enter(id)) if id=="1"));
        assert!(matches!(
            frame(&mut state, click(1152., 725.)),
            Some(Action::Manage)
        ));
        frame(&mut state, key(Key::ArrowUp));
        frame(&mut state, key(Key::ArrowLeft));
        assert_eq!(state.draft.selected_connection_id.as_deref(), Some("11"));
        for _ in 0..15 {
            frame(&mut state, vec![]);
        }
        // The last row is visible after wrapping, and does not overlap Create.
        assert!(frame(&mut state, click(1180., 565.)).is_none());
        assert_eq!(state.draft.selected_connection_id.as_deref(), Some("11"));
        assert!(matches!(frame(&mut state,key(Key::Enter)),Some(Action::Enter(id)) if id=="11"));
        assert!(matches!(frame(&mut state,click(682.,704.)),Some(Action::Enter(id)) if id=="11"));
        frame(&mut state, key(Key::ArrowDown));
        assert_eq!(state.draft.selected_connection_id.as_deref(), Some("0"));
        assert!(matches!(
            frame(&mut state, key(Key::Escape)),
            Some(Action::Close)
        ));
        assert!(state.active_url.is_empty());
    }
}
