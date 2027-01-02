//! Preview controls only. Camera and model use the native, offscreen glue stage.
//! Never mutate the desktop snapshot, saved appearance, or active connection here.
use benilla_app::companion_renderer::CompanionSelectorBackground;
use bevy_egui::egui::{self, Color32, Rect};
use std::f32::consts::TAU;

#[derive(Clone, Copy)]
struct Orbit {
    yaw: f32,
    zoom: f32,
    race: Option<u64>,
}

impl Orbit {
    fn initial(creating: bool) -> Self {
        Self {
            // Native character customization starts 15 degrees off axis.
            yaw: if creating { -15_f32.to_radians() } else { 0.0 },
            zoom: 0.0,
            race: None,
        }
    }

    fn select_race(&mut self, race: Option<u64>) {
        if self.race != race {
            *self = Self::initial(true);
            self.race = race;
        }
    }

    fn adjust(&mut self, turn: f32, zoom: f32) {
        self.yaw = (self.yaw + turn).rem_euclid(TAU);
        self.zoom = (self.zoom + zoom).clamp(0., 1.);
    }
}

/// A centre crop, preserving the aspect of the native landscape camera on a tall panel.
fn crop(aspect: f32) -> Rect {
    let fraction = aspect / (16. / 9.);
    Rect::from_center_size(
        egui::pos2(0.5, 0.5),
        egui::vec2(fraction.min(1.), fraction.recip().min(1.)),
    )
}

pub fn roster_stage(
    ui: &mut egui::Ui,
    rect: Rect,
    scene: Option<egui::TextureId>,
    selector: &mut CompanionSelectorBackground,
    appearance: &serde_json::Value,
    turn: f32,
) {
    stage(ui, rect, scene, selector, appearance, false, turn);
}

/// The original ModelFFX fills the canvas. Its rotation surface leaves the two
/// control columns, name field and footer to the widgets painted over it.
pub fn creator_stage(
    ui: &mut egui::Ui,
    rect: Rect,
    scene: Option<egui::TextureId>,
    selector: &mut CompanionSelectorBackground,
    appearance: &serde_json::Value,
    turn: f32,
) {
    stage(ui, rect, scene, selector, appearance, true, turn);
}

fn creator_input(canvas: Rect) -> Rect {
    Rect::from_min_max(
        canvas.min + egui::vec2(245., 0.),
        egui::pos2(canvas.right() - 265., canvas.top() + 650.),
    )
    .intersect(canvas)
}

fn roster_input(canvas: Rect) -> Rect {
    Rect::from_min_max(
        canvas.min + egui::vec2(0., 136.),
        canvas.max - egui::vec2(265., 100.),
    )
}
fn stage_turn(dx: f32, button_degrees: f32) -> f32 {
    // CharacterCreateFrame_OnUpdate uses CharacterSelect's 0.6 degrees per pixel.
    (dx * 0.6 + button_degrees).to_radians()
}

fn stage(
    ui: &mut egui::Ui,
    rect: Rect,
    scene: Option<egui::TextureId>,
    selector: &mut CompanionSelectorBackground,
    appearance: &serde_json::Value,
    creating: bool,
    turn: f32,
) {
    let id = ui.id().with(("role-stage", creating));
    let mut orbit = ui
        .data_mut(|data| data.get_temp::<Orbit>(id))
        .unwrap_or_else(|| Orbit::initial(creating));
    let with_model = appearance.get("race").is_some();
    if with_model {
        let input = if creating {
            orbit.select_race(appearance["race"].as_u64());
            creator_input(rect)
        } else {
            roster_input(rect)
        };
        let response = ui.interact(input, id, egui::Sense::click_and_drag());
        let scroll = if response.hovered() {
            ui.input(|i| i.smooth_scroll_delta.y)
        } else {
            0.
        };
        let dx = response.drag_delta().x;
        let delta = stage_turn(dx, turn);
        orbit.adjust(delta, scroll / 240.);
        if response.double_clicked() {
            orbit.zoom = if orbit.zoom < 0.5 { 1. } else { 0. };
        }
        let cursor = if response.dragged() {
            egui::CursorIcon::Grabbing
        } else {
            egui::CursorIcon::Grab
        };
        response.on_hover_cursor(cursor);
        ui.data_mut(|data| data.insert_temp(id, orbit));
    }
    selector.visible = true;
    // The local editor supplies its own Wrath starting gear.
    // Blood Elf and Death Knight stages face the opposite side of the seat.
    let reverse = appearance["_wrath_gallery"] == true
        && (appearance["race"] == 10 || appearance["class_id"] == 6);
    selector.set_avatar(
        appearance,
        creating && appearance["_wrath_gallery"] != true,
        orbit.yaw + if reverse { std::f32::consts::PI } else { 0. },
        orbit.zoom,
    );
    let painter = ui.painter_at(rect);
    let waiting = id.with("waiting");
    if let Some(image) = scene.filter(|_| selector.ready) {
        ui.data_mut(|d| d.remove::<f64>(waiting));
        painter.image(image, rect, crop(rect.aspect_ratio()), Color32::WHITE);
    } else {
        let now = ui.input(|i| i.time);
        let since = ui.data_mut(|d| *d.get_temp_mut_or(waiting, now));
        let message = if now - since > 12. {
            "预览加载较慢，请检查本机游戏资源"
        } else {
            "正在加载场景…"
        };
        painter.rect_filled(rect, 0., Color32::from_rgb(20, 17, 16));
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            message,
            egui::FontId::proportional(16.),
            crate::skin::GOLD,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turning_does_not_accumulate_unbounded_angles_or_overzoom() {
        let mut view = Orbit::initial(true);
        view.adjust(20. * TAU, 3.);
        assert!((view.yaw - 345_f32.to_radians()).abs() < 1e-4);
        assert_eq!(view.zoom, 1.);
        view.adjust(-TAU, -4.);
        assert_eq!(view.zoom, 0.);
        assert_eq!(Orbit::initial(false).yaw, 0.);
    }

    #[test]
    fn roster_drag_does_not_capture_the_list_or_enter_and_rotation_controls() {
        let area = roster_input(Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1365., 768.),
        ));
        assert!(area.contains(egui::pos2(681., 390.)));
        for point in [
            egui::pos2(1180., 255.),
            egui::pos2(682., 706.),
            egui::pos2(700., 742.),
        ] {
            assert!(!area.contains(point));
        }
    }

    #[test]
    fn creator_canvas_does_not_capture_the_controls() {
        let canvas = Rect::from_min_size(egui::pos2(5., 9.), egui::vec2(1365., 768.));
        let input = creator_input(canvas);
        assert_eq!(input.min, egui::pos2(250., 9.));
        assert_eq!(input.max, egui::pos2(1105., 659.));
        assert!(input.contains(canvas.center()));
        assert!(!input.contains(egui::pos2(270., 750.)));
        assert!(!input.contains(egui::pos2(684., 700.)));
    }

    #[test]
    fn native_rotation_combines_drag_and_buttons_until_race_changes() {
        let mut orbit = Orbit::initial(true);
        orbit.select_race(Some(1));
        orbit.adjust(stage_turn(50., -2.), 0.5);
        orbit.select_race(Some(1));
        assert!((orbit.yaw.to_degrees() - 13.).abs() < 1e-4);
        assert_eq!(orbit.zoom, 0.5);
        orbit.select_race(Some(5));
        assert_eq!(orbit.yaw, -15_f32.to_radians());
        assert_eq!(orbit.zoom, 0.);
        orbit.select_race(Some(1));
        assert_eq!(orbit.yaw, -15_f32.to_radians());
    }

    #[test]
    fn square_or_portrait_stage_never_stretches_the_model() {
        for aspect in [470. / 506., 1., 16. / 9., 2.] {
            let uv = crop(aspect);
            assert!((uv.aspect_ratio() * (16. / 9.) - aspect).abs() < 1e-5);
            assert_eq!(uv.center(), egui::pos2(0.5, 0.5));
            assert!(uv.width() <= 1. && uv.height() <= 1.);
        }
    }
}
