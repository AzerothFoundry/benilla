//! Preview controls only. Camera and model use the native, offscreen glue stage.
//! Never mutate the desktop snapshot, saved appearance, or active connection here.
use benilla_app::companion_renderer::CompanionSelectorBackground;
use bevy_egui::egui::{self, Color32, Rect};
use std::f32::consts::TAU;

#[derive(Clone, Copy)]
struct Orbit {
    yaw: f32,
    zoom: f32,
}

impl Orbit {
    fn initial(creating: bool) -> Self {
        Self {
            // Native character customization starts 15 degrees off axis.
            yaw: if creating { -15_f32.to_radians() } else { 0.0 },
            zoom: 0.0,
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

pub fn show(
    ui: &mut egui::Ui,
    rect: Rect,
    scene: Option<egui::TextureId>,
    selector: &mut CompanionSelectorBackground,
    appearance: &serde_json::Value,
    creating: bool,
) {
    let id = ui.id().with(("role-stage", creating));
    let mut orbit = ui
        .data_mut(|data| data.get_temp::<Orbit>(id))
        .unwrap_or_else(|| Orbit::initial(creating));
    let with_model = appearance.get("race").is_some();
    if with_model {
        let response = ui.interact(rect, id, egui::Sense::click_and_drag());
        let scroll = if response.hovered() {
            ui.input(|i| i.smooth_scroll_delta.y)
        } else {
            0.
        };
        orbit.adjust(
            response.drag_delta().x / rect.width().max(1.) * TAU,
            scroll / 240.,
        );
        if response.double_clicked() {
            orbit.zoom = if orbit.zoom < 0.5 { 1. } else { 0. };
        }
        let cursor = if response.dragged() {
            egui::CursorIcon::Grabbing
        } else {
            egui::CursorIcon::Grab
        };
        response
            .on_hover_cursor(cursor)
            .on_hover_text("拖动旋转 · 滚轮缩放 · 双击切换全身和面部");
        ui.data_mut(|data| data.insert_temp(id, orbit));
    }
    selector.visible = true;
    selector.set_avatar(appearance, creating, orbit.yaw, orbit.zoom);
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
    fn square_or_portrait_stage_never_stretches_the_model() {
        for aspect in [470. / 506., 1., 16. / 9., 2.] {
            let uv = crop(aspect);
            assert!((uv.aspect_ratio() * (16. / 9.) - aspect).abs() < 1e-5);
            assert_eq!(uv.center(), egui::pos2(0.5, 0.5));
            assert!(uv.width() <= 1. && uv.height() <= 1.);
        }
    }
}
