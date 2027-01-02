//! Common GlueXML geometry, text, buttons and rotation controls. All textures
//! come from the same locally mounted patch chain as the two model stages.
use crate::skin::{WowSkin, GOLD};
use bevy_egui::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, Response, Ui};

pub(crate) fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}
pub(crate) fn text(ui: &Ui, p: egui::Pos2, anchor: Align2, label: &str, size: f32, color: Color32) {
    let font = FontId::proportional(size);
    let painter = ui.painter();
    for shift in [vec2(1.4, 1.4), vec2(-1., -1.), vec2(1., -1.), vec2(-1., 1.)] {
        painter.text(p + shift, anchor, label, font.clone(), Color32::BLACK);
    }
    painter.text(p, anchor, label, font, color);
}
pub(crate) struct Art<'a>(pub &'a WowSkin);
impl Art<'_> {
    pub(crate) fn draw(&self, ui: &Ui, name: &str, r: Rect, src: Rect) -> bool {
        if let Some(t) = self.0.create.get(name) {
            ui.painter().image(t.id(), r, src, Color32::WHITE);
            true
        } else {
            false
        }
    }
    pub(crate) fn button(&self, ui: &Ui, r: Rect, label: &str, enabled: bool) -> bool {
        self.confirm(ui, r, label, enabled, false)
    }
    pub(crate) fn confirm(&self, ui: &Ui, r: Rect, label: &str, enabled: bool, blue: bool) -> bool {
        let response = hit(ui, r);
        let down = response.is_pointer_button_down_on();
        let texture = if !enabled {
            "Glue-Panel-Button-Disabled"
        } else if down {
            "Glue-Panel-Button-Down"
        } else {
            "Glue-Panel-Button-Up"
        };
        let src = rect(0., 0., 0.578125, 0.75);
        if !blue || !self.draw(ui, &format!("{texture}-Blue"), r, src) {
            self.draw(ui, texture, r, src);
        }
        let color = if !enabled {
            Color32::GRAY
        } else if response.hovered() {
            Color32::WHITE
        } else {
            GOLD
        };
        text(
            ui,
            r.center() + if down { vec2(-2., -1.) } else { vec2(-3., -2.) },
            Align2::CENTER_CENTER,
            label,
            if r.height() >= 50. {
                18.
            } else if r.width() < 115. {
                14.
            } else {
                17.
            },
            color,
        );
        enabled && response.clicked()
    }
}
pub(crate) fn hit(ui: &Ui, r: Rect) -> Response {
    ui.interact(
        r,
        ui.id()
            .with(("glue-control", r.left() as i32, r.top() as i32)),
        egui::Sense::click(),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}
pub(crate) fn rotation_buttons(ui: &Ui, origin: egui::Pos2) -> [Response; 2] {
    // The 50-unit sprites overlap, but the 31-unit click targets must not.
    [0., 31.].map(|dx| {
        hit(
            ui,
            Rect::from_min_size(origin + vec2(dx + 9.5, 10.), vec2(31., 30.)),
        )
    })
}
/// Both glue screens use the same signed two-degree step while held.
pub(crate) fn turn(arrows: &[Response; 2]) -> f32 {
    if arrows[0].is_pointer_button_down_on() {
        -2.
    } else if arrows[1].is_pointer_button_down_on() {
        2.
    } else {
        0.
    }
}
pub(crate) fn paint_rotation(ui: &Ui, art: &Art<'_>, arrows: &[Response; 2]) {
    for (i, arrow) in arrows.iter().enumerate() {
        let tex = if arrow.is_pointer_button_down_on() {
            "UI-RotationRight-Big-Down"
        } else {
            "UI-RotationRight-Big-Up"
        };
        art.draw(
            ui,
            tex,
            arrow.rect.expand2(vec2(9.5, 10.)),
            if i == 0 {
                Rect {
                    min: pos2(1., 0.),
                    max: pos2(0., 1.),
                }
            } else {
                rect(0., 0., 1., 1.)
            },
        );
    }
}
