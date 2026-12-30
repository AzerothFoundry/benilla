//! WoW artwork is loaded read-only from the user's patch chain, never bundled.
//! Frame border layout follows benilla-ui's stock backdrop (`0x77e8d0`/`0x77f0c0`);
//! button caps follow the install's UIPanelButtonTemplate2 (UIPanelTemplates.xml).
use bevy_egui::egui::{self, Color32, FontFamily, FontId, Pos2, Rect, TextureHandle, Vec2};
use std::path::Path;

pub const GOLD: Color32 = Color32::from_rgb(255, 209, 0);
pub struct SelectorLayout {
    pub logo: Rect,
    pub manage: Rect,
    pub list: Rect,
    pub enter: Rect,
    pub exit: Rect,
}
pub fn selector_layout(rect: Rect) -> SelectorLayout {
    let x = rect.center().x;
    let top = rect.top();
    let bottom = rect.bottom();
    SelectorLayout {
        logo: Rect::from_center_size(Pos2::new(x, top + 84.), Vec2::new(240., 120.)),
        manage: Rect::from_center_size(Pos2::new(x, top + 166.), Vec2::new(160., 28.)),
        list: Rect::from_min_size(Pos2::new(x - 170., top + 194.), Vec2::new(340., 544.)),
        enter: Rect::from_min_size(Pos2::new(x - 170., bottom - 52.), Vec2::new(160., 28.)),
        exit: Rect::from_min_size(Pos2::new(x + 10., bottom - 52.), Vec2::new(160., 28.)),
    }
}
fn cover_uv(source: f32, target: f32) -> Rect {
    if source > target {
        let visible = target / source;
        Rect::from_min_max(
            Pos2::new((1. - visible) / 2., 0.),
            Pos2::new((1. + visible) / 2., 1.),
        )
    } else {
        let visible = source / target;
        Rect::from_min_max(
            Pos2::new(0., (1. - visible) / 2.),
            Pos2::new(1., (1. + visible) / 2.),
        )
    }
}
#[derive(Clone)]
pub struct WowSkin {
    background: TextureHandle,
    border: TextureHandle,
    up: TextureHandle,
    down: TextureHandle,
    disabled: TextureHandle,
    highlight: TextureHandle,
    role_highlight: TextureHandle,
    selector_background: TextureHandle,
    selector_border: TextureHandle,
    pub create: std::collections::HashMap<String, TextureHandle>,
    pub selector_logo: Option<TextureHandle>,
    selector_horde: Option<TextureHandle>,
    selector_alliance: Option<TextureHandle>,
    check_up: TextureHandle,
    check_down: TextureHandle,
    check_mark: TextureHandle,
    loading_bar: Option<(TextureHandle, TextureHandle)>,
    slider_knob: TextureHandle,
    scroll_knob: TextureHandle,
    fonts: egui::FontDefinitions,
}
impl WowSkin {
    /// Call once an egui context exists. No archive writes, network or game login.
    pub fn load(data_dir: &Path, ctx: &egui::Context) -> Result<Self, String> {
        let chain = benilla_formats::Chain::open(data_dir)
            .map_err(|e| format!("资源目录 {}：{e:#}", data_dir.display()))?;
        let upload =
            |chain: &benilla_formats::Chain, name: &str| -> Result<TextureHandle, String> {
                let bytes = chain
                    .read(&format!("{name}.blp"))
                    .map_err(|e| format!("{name}.blp: {e:#}"))?;
                let decoded = benilla_blp::decode(&bytes).map_err(|e| format!("{name}: {e:?}"))?;
                let mip = decoded.mips.first().ok_or("BLP has no base level")?;
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [mip.width as usize, mip.height as usize],
                    &mip.rgba,
                );
                Ok(ctx.load_texture(name, image, egui::TextureOptions::LINEAR))
            };
        let texture = |name: &str| upload(&chain, name);
        let bar = |assets: &benilla_formats::Chain| {
            Some((
                upload(assets, r"Interface\Glues\LoadingBar\Loading-BarBorder").ok()?,
                upload(assets, r"Interface\Glues\LoadingBar\Loading-BarFill").ok()?,
            ))
        };
        // Older user caches predate the loading art. The standalone bundle
        // can still provide it during the first extraction after an upgrade.
        let loading_bar = bar(&chain).or_else(|| {
            let exe = std::env::current_exe().ok()?;
            let bundled = exe.parent()?.parent()?.join("Resources/Data");
            if bundled == data_dir || !bundled.is_dir() {
                return None;
            }
            bar(&benilla_formats::Chain::open(&bundled).ok()?)
        });
        let mut fonts = egui::FontDefinitions::default();
        let mut installed = Vec::new();
        // Chinese install's own font first, then the stock Latin face and local CJK fallback.
        for (name, bytes) in [
            ("wow-zh", read_font(&chain, data_dir, "Fonts\\FZLBJW.TTF")),
            (
                "wow-latin",
                read_font(&chain, data_dir, "Fonts\\FRIZQT__.TTF"),
            ),
        ] {
            if let Some(bytes) = bytes {
                fonts
                    .font_data
                    .insert(name.into(), egui::FontData::from_owned(bytes).into());
                installed.push(name.to_owned());
            }
        }
        if let Some(bytes) = system_cjk_font() {
            fonts
                .font_data
                .insert("local-cjk".into(), egui::FontData::from_owned(bytes).into());
            installed.push("local-cjk".into());
        }
        if installed.is_empty() {
            return Err("未找到游戏字体，请选择完整的 WoW Data 目录".into());
        }
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            let existing = fonts.families.entry(family).or_default();
            installed
                .iter()
                .rev()
                .for_each(|name| existing.insert(0, name.clone()));
        }
        Ok(Self {
            loading_bar,
            create: [
                (
                    "CharacterCreate",
                    &[
                        "UI-CharacterCreate-Races",
                        "UI-CharacterCreate-Classes",
                        "UI-CharacterCreate-Gender",
                        "UI-CharacterCreate-Factions",
                        "UI-CharacterCreate-Background",
                        "UI-CharacterCreate-OuterBorder",
                        "UI-CharacterCreate-Banners",
                        "UI-CharacterCreate-IconShadow",
                        "CharacterCreate-LabelFrame",
                        "UI-RotationRight-Big-Up",
                        "UI-RotationRight-Big-Down",
                    ][..],
                ),
                (
                    "Common",
                    &[
                        "Glue-Panel-Button-Up",
                        "Glue-Panel-Button-Down",
                        "Glue-Panel-Button-Disabled",
                        "TextPanel-Border",
                        "Glue-LeftArrow-Button-Up",
                        "Glue-LeftArrow-Button-Down",
                        "Glue-RightArrow-Button-Up",
                        "Glue-RightArrow-Button-Down",
                    ][..],
                ),
            ]
            .into_iter()
            .flat_map(|(group, entries)| {
                entries.iter().filter_map(move |name| {
                    texture(&format!(r"Interface\Glues\{group}\{name}"))
                        .ok()
                        .map(|t| (name.to_string(), t))
                })
            })
            .collect(),
            selector_logo: texture("Interface\\Glues\\Common\\Glues-WoW-Logo").ok(),
            selector_horde: texture("Interface\\PvPRankBadges\\PvPRankHorde").ok(),
            selector_alliance: texture("Interface\\PvPRankBadges\\PvPRankAlliance").ok(),
            background: texture("Interface\\DialogFrame\\UI-DialogBox-Background")?,
            border: texture("Interface\\DialogFrame\\UI-DialogBox-Border")?,
            up: texture("Interface\\Buttons\\UI-Panel-Button-Up")?,
            down: texture("Interface\\Buttons\\UI-Panel-Button-Down")?,
            disabled: texture("Interface\\Buttons\\UI-Panel-Button-Disabled")?,
            highlight: texture("Interface\\Buttons\\UI-Panel-Button-Highlight")?,
            selector_background: texture("Interface\\Glues\\Common\\Glue-Tooltip-Background")?,
            selector_border: texture("Interface\\Glues\\Common\\Glue-Tooltip-Border")?,
            role_highlight: {
                let bytes = chain
                    .read("Interface\\Glues\\CharacterSelect\\Glue-CharacterSelect-Highlight.blp")
                    .map_err(|e| e.to_string())?;
                let decoded = benilla_blp::decode(&bytes).map_err(|e| format!("{e:?}"))?;
                let mip = decoded.mips.first().ok_or("highlight has no mip")?;
                let mut pixels = mip.rgba.clone();
                for p in pixels.as_chunks_mut::<4>().0 {
                    for c in 0..3 {
                        p[c] = (p[c] as u16 * p[3] as u16 / 255) as u8;
                    }
                    p[3] = 0;
                }
                ctx.load_texture(
                    "stock-selector-additive",
                    egui::ColorImage::from_rgba_premultiplied(
                        [mip.width as usize, mip.height as usize],
                        &pixels,
                    ),
                    egui::TextureOptions::LINEAR,
                )
            },
            check_up: texture("Interface\\Buttons\\UI-CheckBox-Up")?,
            check_down: texture("Interface\\Buttons\\UI-CheckBox-Down")?,
            check_mark: texture("Interface\\Buttons\\UI-CheckBox-Check")?,
            slider_knob: texture("Interface\\Buttons\\UI-SliderBar-Button-Horizontal")?,
            scroll_knob: texture("Interface\\Buttons\\UI-ScrollBar-Knob")?,
            fonts,
        })
    }
    /// Apply once per new context, not every frame (font atlas rebuilds otherwise).
    pub fn apply(&self, ctx: &egui::Context) {
        ctx.set_fonts(self.fonts.clone());
        ctx.style_mut(|s| {
            s.spacing.item_spacing = Vec2::new(10.0, 9.0);
            s.spacing.button_padding = Vec2::new(16.0, 6.0);
            s.spacing.interact_size.y = 26.0;
            s.spacing.scroll = egui::style::ScrollStyle::solid();
            s.spacing.scroll.bar_width = 18.;
            s.spacing.scroll.handle_min_length = 36.;
            s.visuals.widgets.inactive.bg_fill = Color32::from_rgb(105, 79, 36);
            s.visuals.widgets.hovered.bg_fill = Color32::from_rgb(155, 119, 48);
            s.visuals.widgets.active.bg_fill = Color32::from_rgb(190, 148, 55);
            s.visuals.dark_mode = true;
            s.visuals.override_text_color = Some(Color32::from_rgb(238, 231, 210));
            s.visuals.window_fill = Color32::TRANSPARENT;
            s.visuals.panel_fill = Color32::TRANSPARENT;
            s.visuals.extreme_bg_color = Color32::from_rgb(10, 10, 10);
            s.visuals.selection.bg_fill = Color32::from_rgb(91, 34, 21);
            s.visuals.selection.stroke.color = GOLD;
            s.text_styles
                .insert(egui::TextStyle::Heading, FontId::proportional(21.0));
            s.text_styles
                .insert(egui::TextStyle::Body, FontId::proportional(16.0));
            s.text_styles
                .insert(egui::TextStyle::Button, FontId::proportional(16.0));
        });
    }
    /// Paint before the frame's controls. Rect is the outer edge, with 32-point stock border.
    pub fn paint_frame(&self, ui: &egui::Ui, rect: Rect) {
        self.paint_backdrop(
            ui,
            rect,
            rect.shrink(10.),
            &self.background,
            &self.border,
            32.,
            32.,
            Color32::WHITE,
            Color32::WHITE,
        );
    }
    #[allow(clippy::too_many_arguments)] // authored backdrop geometry, textures and independent tints
    fn paint_backdrop(
        &self,
        ui: &egui::Ui,
        rect: Rect,
        background: Rect,
        bg: &TextureHandle,
        border: &TextureHandle,
        edge: f32,
        tile: f32,
        bg_tint: Color32,
        border_tint: Color32,
    ) {
        if rect.width() < 1.0 || rect.height() < 1.0 {
            return;
        }
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        tiles(&painter, bg.id(), background, tile, bg_tint, |r, part| {
            (
                r,
                [
                    Pos2::new(0.0, 0.0),
                    Pos2::new(part.x, 0.0),
                    Pos2::new(part.x, part.y),
                    Pos2::new(0.0, part.y),
                ],
            )
        });
        let edge = edge.min(rect.width() / 2.0).min(rect.height() / 2.0);
        let corners = [
            (4, Rect::from_min_size(rect.left_top(), Vec2::splat(edge))),
            (
                5,
                Rect::from_min_size(rect.right_top() - Vec2::new(edge, 0.0), Vec2::splat(edge)),
            ),
            (
                6,
                Rect::from_min_size(rect.left_bottom() - Vec2::new(0.0, edge), Vec2::splat(edge)),
            ),
            (
                7,
                Rect::from_min_size(rect.right_bottom() - Vec2::splat(edge), Vec2::splat(edge)),
            ),
        ];
        for (slice, r) in corners {
            quad(
                &painter,
                border.id(),
                r,
                atlas_uv(slice, 1.0, false),
                border_tint,
            );
        }
        let sides = [
            (
                0,
                Rect::from_min_max(
                    rect.min + Vec2::new(0., edge),
                    Pos2::new(rect.left() + edge, rect.bottom() - edge),
                ),
                false,
            ),
            (
                1,
                Rect::from_min_max(
                    Pos2::new(rect.right() - edge, rect.top() + edge),
                    rect.max - Vec2::new(0., edge),
                ),
                false,
            ),
            (
                2,
                Rect::from_min_max(
                    rect.min + Vec2::new(edge, 0.),
                    Pos2::new(rect.right() - edge, rect.top() + edge),
                ),
                true,
            ),
            (
                3,
                Rect::from_min_max(
                    Pos2::new(rect.left() + edge, rect.bottom() - edge),
                    rect.max - Vec2::new(edge, 0.),
                ),
                true,
            ),
        ];
        for (slice, r, horizontal) in sides {
            let length = if horizontal { r.width() } else { r.height() };
            let mut at = 0.0;
            while at < length {
                let n = edge.min(length - at);
                let segment = if horizontal {
                    Rect::from_min_size(r.min + Vec2::new(at, 0.), Vec2::new(n, edge))
                } else {
                    Rect::from_min_size(r.min + Vec2::new(0., at), Vec2::new(edge, n))
                };
                quad(
                    &painter,
                    border.id(),
                    segment,
                    atlas_uv(slice, n / edge, horizontal),
                    border_tint,
                );
                at += n;
            }
        }
    }
    /// Standard egui keyboard/mouse activation and enabled semantics, with stock 3-piece artwork.
    pub fn button(&self, ui: &mut egui::Ui, label: &str) -> egui::Response {
        self.button_width(ui, label, 0.)
    }
    pub fn button_width(&self, ui: &mut egui::Ui, label: &str, width: f32) -> egui::Response {
        let text_width = ui
            .painter()
            .layout_no_wrap(label.to_owned(), FontId::proportional(16.0), GOLD)
            .size()
            .x;
        let response = ui.add(
            egui::Button::new(label)
                .frame(false)
                .min_size(Vec2::new((text_width + 32.0).max(80.0).max(width), 28.0)),
        );
        if ui.is_rect_visible(response.rect) {
            let enabled = ui.is_enabled();
            let texture = if !enabled {
                &self.disabled
            } else if response.is_pointer_button_down_on() {
                &self.down
            } else {
                &self.up
            };
            button_three(ui.painter(), texture.id(), response.rect, Color32::WHITE);
            if enabled && (response.hovered() || response.has_focus()) {
                button_three(
                    ui.painter(),
                    self.highlight.id(),
                    response.rect,
                    Color32::from_white_alpha(115),
                );
            }
            let offset = if response.is_pointer_button_down_on() {
                Vec2::new(1.0, 1.0)
            } else {
                Vec2::ZERO
            };
            ui.painter().text(
                response.rect.center() + offset + Vec2::new(1., 1.),
                egui::Align2::CENTER_CENTER,
                label,
                FontId::proportional(16.0),
                Color32::BLACK,
            );
            ui.painter().text(
                response.rect.center() + offset,
                egui::Align2::CENTER_CENTER,
                label,
                FontId::proportional(16.0),
                if enabled { GOLD } else { Color32::GRAY },
            );
        }
        response
    }
    pub fn paint_selector(
        &self,
        ui: &egui::Ui,
        rect: Rect,
        race: Option<u8>,
        scene: Option<egui::TextureId>,
    ) {
        let canvas = rect.shrink(12.);
        let layout = selector_layout(rect);
        if let Some(image) = scene {
            ui.painter().image(
                image,
                canvas,
                cover_uv(16. / 9., canvas.aspect_ratio()),
                Color32::WHITE,
            );
        }
        if let Some(logo) = &self.selector_logo {
            ui.painter().image(
                logo.id(),
                layout.logo,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                Color32::WHITE,
            );
        }
        let faction = if matches!(race, Some(2 | 5 | 6 | 8)) {
            self.selector_horde.as_ref()
        } else if race.is_some() {
            self.selector_alliance.as_ref()
        } else {
            None
        };
        if let Some(image) = faction {
            let target = Rect::from_min_size(
                Pos2::new(canvas.right() - 44., canvas.top() + 18.),
                Vec2::splat(32.),
            );
            ui.painter().image(
                image.id(),
                target,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                Color32::from_white_alpha(160),
            );
        }
        let panel = layout.list.expand2(Vec2::new(24., 8.));
        // CharacterSelect.xml BackgroundInsets: left10, right5, top4, bottom9.
        let fill = Rect::from_min_max(
            panel.min + Vec2::new(10., 4.),
            panel.max - Vec2::new(5., 9.),
        );
        self.paint_backdrop(
            ui,
            panel,
            fill,
            &self.selector_background,
            &self.selector_border,
            16.,
            16.,
            Color32::from_rgba_unmultiplied(23, 23, 23, 217),
            Color32::from_rgb(204, 204, 204),
        );
    }
    pub fn create_panel(&self, ui: &egui::Ui, r: Rect, horde: bool, name: bool) {
        let bg = if name {
            Color32::from_rgba_unmultiplied(11, 10, 27, 225)
        } else if horde {
            Color32::from_rgba_unmultiplied(48, 13, 13, 207)
        } else {
            Color32::from_rgba_unmultiplied(23, 23, 48, 207)
        };
        let edge = if name { 16. } else { 32. };
        let border = if name {
            &self.selector_border
        } else {
            self.create
                .get("TextPanel-Border")
                .unwrap_or(&self.selector_border)
        };
        let fill = Rect::from_min_max(r.min + Vec2::new(8., 4.), r.max - Vec2::new(5., 7.));
        ui.painter().rect_filled(fill, 4., bg);
        self.paint_backdrop(
            ui,
            r,
            fill,
            &self.selector_background,
            border,
            edge,
            edge,
            Color32::TRANSPARENT,
            Color32::from_gray(180),
        );
    }
    pub fn character_row(
        &self,
        ui: &mut egui::Ui,
        name: &str,
        subtitle: &str,
        location: &str,
        selected: bool,
    ) -> egui::Response {
        let (rect, response) = ui.allocate_exact_size(
            Vec2::new(ui.available_width().min(340.), 60.0),
            egui::Sense::click(),
        );
        if selected || response.hovered() {
            ui.painter().image(
                self.role_highlight.id(),
                rect.expand2(Vec2::new(0., 6.)),
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                if selected {
                    Color32::WHITE
                } else {
                    Color32::from_white_alpha(90)
                },
            );
        }
        ui.painter().text(
            rect.left_top() + Vec2::new(20., 2.),
            egui::Align2::LEFT_TOP,
            name,
            FontId::proportional(18.),
            if response.hovered() {
                Color32::WHITE
            } else {
                Color32::from_rgb(255, 199, 0)
            },
        );
        if !subtitle.is_empty() {
            ui.painter().text(
                rect.left_top() + Vec2::new(20., 22.),
                egui::Align2::LEFT_TOP,
                subtitle,
                FontId::proportional(11.),
                Color32::WHITE,
            );
        }
        ui.painter().text(
            rect.left_top() + Vec2::new(20., 37.),
            egui::Align2::LEFT_TOP,
            location,
            FontId::proportional(11.),
            Color32::GRAY,
        );
        response
    }
    pub fn scale_slider(&self, ui: &mut egui::Ui, value: &mut f32) -> egui::Response {
        self.value_slider(ui, value, 25., 400.)
    }
    pub fn value_slider(
        &self,
        ui: &mut egui::Ui,
        value: &mut f32,
        min: f32,
        max: f32,
    ) -> egui::Response {
        let (rect, mut response) =
            ui.allocate_exact_size(Vec2::new(180., 24.), egui::Sense::click_and_drag());
        if ui.is_enabled()
            && (response.dragged() || response.clicked())
            && response.interact_pointer_pos().is_some()
        {
            let point = response.interact_pointer_pos().unwrap();
            *value = min
                + (max - min) * ((point.x - rect.left() - 8.) / (rect.width() - 16.)).clamp(0., 1.);
            response.mark_changed();
        }
        let track = Rect::from_center_size(rect.center(), Vec2::new(rect.width() - 12., 6.));
        ui.painter()
            .rect_filled(track, 2., Color32::from_rgb(25, 20, 12));
        ui.painter().rect_stroke(
            track,
            2.,
            egui::Stroke::new(1_f32, Color32::from_rgb(132, 107, 63)),
            egui::StrokeKind::Outside,
        );
        let x = egui::lerp(
            (rect.left() + 8.)..=(rect.right() - 8.),
            ((*value - min) / (max - min)).clamp(0., 1.),
        );
        ui.painter().image(
            self.slider_knob.id(),
            Rect::from_center_size(Pos2::new(x, rect.center().y), Vec2::new(24., 28.)),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
            Color32::WHITE,
        );
        response
    }
    pub fn scroll_art(&self, ui: &egui::Ui, inner: Rect, content: Vec2, offset: Vec2) {
        if content.y <= inner.height() {
            return;
        }
        let track = Rect::from_min_size(
            Pos2::new(inner.right() + 4., inner.top()),
            Vec2::new(18., inner.height()),
        );
        ui.painter()
            .rect_filled(track, 1., Color32::from_rgb(15, 12, 8));
        ui.painter().rect_stroke(
            track,
            1.,
            egui::Stroke::new(1_f32, Color32::from_rgb(110, 96, 74)),
            egui::StrokeKind::Inside,
        );
        let height = (inner.height() * inner.height() / content.y)
            .max(36.)
            .min(inner.height());
        let y = track.top()
            + (track.height() - height) * (offset.y / (content.y - inner.height())).clamp(0., 1.);
        ui.painter().image(
            self.scroll_knob.id(),
            Rect::from_min_size(Pos2::new(track.left(), y), Vec2::new(18., height)),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
            Color32::WHITE,
        );
    }
    pub fn checkbox(&self, ui: &mut egui::Ui, checked: &mut bool, label: &str) -> egui::Response {
        let mut response = ui
            .horizontal(|ui| {
                let (rect, r) = ui.allocate_exact_size(Vec2::splat(24.), egui::Sense::click());
                let base = if r.is_pointer_button_down_on() {
                    &self.check_down
                } else {
                    &self.check_up
                };
                let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.));
                ui.painter().image(base.id(), rect, uv, Color32::WHITE);
                if *checked {
                    ui.painter()
                        .image(self.check_mark.id(), rect, uv, Color32::WHITE);
                }
                if r.hovered() {
                    // Stock highlight is additive; alpha compositing it hides the check.
                    ui.painter().rect_stroke(
                        rect.shrink(3.),
                        2.,
                        egui::Stroke::new(1_f32, GOLD),
                        egui::StrokeKind::Inside,
                    );
                }
                r.union(ui.add(egui::Label::new(label).sense(egui::Sense::click())))
            })
            .inner;
        if response.clicked() {
            *checked = !*checked;
            response.mark_changed();
        }
        response
    }
    #[cfg(test)]
    pub fn heading(&self, ui: &mut egui::Ui, text: &str) -> egui::Response {
        ui.heading(egui::RichText::new(text).color(GOLD))
    }
}
/// The 4:3 loading screen uses a 16:1 frame over a 7/8-width, half-height
/// fill. Older resource caches do not contain these optional textures.
pub fn loading_progress(ui: &mut egui::Ui, skin: Option<&WowSkin>, progress: f32) {
    let progress = progress.clamp(0., 1.);
    let width = ui.available_width();
    let bar_width = width.min(608.);
    let height = (bar_width / 16.).max(32.);
    let (area, _) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::hover());
    let frame = Rect::from_center_size(area.center(), Vec2::new(bar_width, height));
    let slot = Rect::from_center_size(area.center(), Vec2::new(bar_width * 0.875, height * 0.5));
    let mut fill_rect = slot;
    fill_rect.max.x = slot.left() + progress * slot.width();
    let painter = ui.painter();
    if let Some((border, fill)) = skin.and_then(|s| s.loading_bar.as_ref()) {
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.));
        painter.rect_filled(slot, 0., Color32::BLACK);
        if progress > 0. {
            painter.image(fill.id(), fill_rect, uv, Color32::WHITE);
        }
        painter.image(border.id(), frame, uv, Color32::WHITE);
    } else {
        for (margin, color) in [
            (5., [28, 18, 12]),
            (4., [163, 118, 53]),
            (3., [233, 199, 120]),
            (2., [73, 48, 25]),
            (0., [5, 13, 29]),
        ] {
            painter.rect_filled(
                slot.expand(margin),
                3.,
                Color32::from_rgb(color[0], color[1], color[2]),
            );
        }
        if progress > 0. {
            for (start, end, color) in [
                (0., 0.12, [49, 134, 231]),
                (0.12, 0.24, [144, 227, 255]),
                (0.24, 0.50, [49, 164, 255]),
                (0.50, 0.85, [15, 94, 209]),
                (0.85, 1., [8, 53, 142]),
            ] {
                let mut stripe = fill_rect;
                stripe.min.y = slot.top() + slot.height() * start;
                stripe.max.y = slot.top() + slot.height() * end;
                painter.rect_filled(stripe, 0., Color32::from_rgb(color[0], color[1], color[2]));
            }
        }
    }
    let label = format!("{:.0}%", progress * 100.);
    for (offset, color) in [
        (Vec2::splat(1.), Color32::BLACK),
        (Vec2::ZERO, Color32::WHITE),
    ] {
        painter.text(
            area.center() + offset,
            egui::Align2::CENTER_CENTER,
            &label,
            FontId::proportional(14.),
            color,
        );
    }
}

fn read_font(chain: &benilla_formats::Chain, data: &Path, name: &str) -> Option<Vec<u8>> {
    chain.read(name).ok().or_else(|| {
        // Loose fonts are supported read-only beside or inside the user's install.
        let file = name.rsplit('\\').next()?;
        [
            data.join("Fonts").join(file),
            data.parent()?.join("Fonts").join(file),
            data.parent()?.join(file),
        ]
        .into_iter()
        .find_map(|p| std::fs::read(p).ok())
    })
}
fn system_cjk_font() -> Option<Vec<u8>> {
    [
        "/System/Library/Fonts/PingFang.ttc",
        "/System/Library/Fonts/STHeiti Light.ttc",
        "C:\\Windows\\Fonts\\msyh.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    ]
    .iter()
    .find_map(|p| std::fs::read(p).ok())
}
fn atlas_uv(slice: u8, fraction: f32, horizontal: bool) -> [Pos2; 4] {
    let u = slice as f32 / 8.;
    let v = (slice + 1) as f32 / 8.;
    if horizontal {
        [
            Pos2::new(u, fraction),
            Pos2::new(u, 0.),
            Pos2::new(v, 0.),
            Pos2::new(v, fraction),
        ]
    } else {
        [
            Pos2::new(u, 0.),
            Pos2::new(v, 0.),
            Pos2::new(v, fraction),
            Pos2::new(u, fraction),
        ]
    }
}
fn quad(
    painter: &egui::Painter,
    texture: egui::TextureId,
    rect: Rect,
    uv: [Pos2; 4],
    tint: Color32,
) {
    let mut mesh = egui::Mesh::with_texture(texture);
    for (pos, uv) in [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ]
    .into_iter()
    .zip(uv)
    {
        mesh.vertices.push(egui::epaint::Vertex {
            pos,
            uv,
            color: tint,
        });
    }
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    painter.add(egui::Shape::mesh(mesh));
}
fn tiles(
    painter: &egui::Painter,
    texture: egui::TextureId,
    rect: Rect,
    size: f32,
    tint: Color32,
    uv: impl Fn(Rect, Vec2) -> (Rect, [Pos2; 4]),
) {
    let mut y = rect.top();
    while y < rect.bottom() {
        let mut x = rect.left();
        while x < rect.right() {
            let r = Rect::from_min_size(
                Pos2::new(x, y),
                Vec2::new(size.min(rect.right() - x), size.min(rect.bottom() - y)),
            );
            let (r, uv) = uv(r, r.size() / size);
            quad(painter, texture, r, uv, tint);
            x += size;
        }
        y += size;
    }
}
fn button_three(painter: &egui::Painter, texture: egui::TextureId, rect: Rect, tint: Color32) {
    let cap = (12. * rect.height() / 22.).min(rect.width() / 2.);
    let spans = [
        (rect.left(), rect.left() + cap, 0., 0.09375),
        (rect.left() + cap, rect.right() - cap, 0.09375, 0.53125),
        (rect.right() - cap, rect.right(), 0.53125, 0.625),
    ];
    for (x0, x1, u0, u1) in spans {
        painter.image(
            texture,
            Rect::from_min_max(Pos2::new(x0, rect.top()), Pos2::new(x1, rect.bottom())),
            Rect::from_min_max(Pos2::new(u0, 0.), Pos2::new(u1, 0.6875)),
            tint,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn atlas_edges_use_stock_slices_and_rotate_top() {
        assert_eq!(
            atlas_uv(4, 1.0, false),
            [
                Pos2::new(0.5, 0.0),
                Pos2::new(0.625, 0.0),
                Pos2::new(0.625, 1.0),
                Pos2::new(0.5, 1.0)
            ]
        );
        assert_eq!(
            atlas_uv(2, 0.5, true),
            [
                Pos2::new(0.25, 0.5),
                Pos2::new(0.25, 0.0),
                Pos2::new(0.375, 0.0),
                Pos2::new(0.375, 0.5)
            ]
        );
    }
    #[test]
    fn loads_real_install_art_and_font_when_available() {
        let data = benilla_formats::wow_data_or_skip!();
        let context = egui::Context::default();
        let skin =
            WowSkin::load(Path::new(&data), &context).expect("actual WoW skin art and fonts");
        assert_eq!(skin.border.size(), [256, 32]);
        assert_eq!(skin.background.size(), [64, 64]);
        assert_eq!(skin.up.size(), [128, 32]);
        assert!(
            skin.fonts.font_data.contains_key("wow-zh")
                || skin.fonts.font_data.contains_key("wow-latin")
        );
        skin.apply(&context);
        let _ = context.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                skin.paint_frame(ui, ui.max_rect());
                skin.heading(ui, "桌宠设置 / Settings");
                skin.button(ui, "保存并连接");
            });
        });
    }
}

#[cfg(test)]
fn slider_value(pointer: f32, left: f32, right: f32) -> f32 {
    25. + 375. * ((pointer - left) / (right - left).max(1.)).clamp(0., 1.)
}
#[cfg(test)]
mod control_tests {
    use super::*;
    #[test]
    fn scale_track_clicks_clamp_and_interpolate() {
        assert_eq!(slider_value(-5., 0., 100.), 25.);
        assert_eq!(slider_value(100., 0., 100.), 400.);
        assert_eq!(slider_value(20., 0., 100.), 100.);
    }
}

#[cfg(test)]
mod interaction_tests {
    use super::*;
    #[test]
    fn checkbox_hover_preserves_value_and_click_changes_it() {
        let data = benilla_formats::wow_data_or_skip!();
        let ctx = egui::Context::default();
        let skin = WowSkin::load(Path::new(&data), &ctx).unwrap();
        let mut checked = true;
        let mut rect = Rect::NOTHING;
        let mut frame = |events: Vec<egui::Event>, checked: &mut bool| {
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        rect = skin.checkbox(ui, checked, "头盔").rect;
                    });
                },
            );
            rect.center()
        };
        let point = frame(vec![], &mut checked);
        frame(vec![egui::Event::PointerMoved(point)], &mut checked);
        assert!(checked, "hover must never toggle");
        frame(
            vec![egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            }],
            &mut checked,
        );
        frame(
            vec![egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
            &mut checked,
        );
        assert!(!checked, "click toggles once");
    }
}

#[cfg(test)]
mod selector_interaction_tests {
    use super::*;
    #[test]
    fn row_hover_click_double_click_and_equal_footer_widths() {
        let data = benilla_formats::wow_data_or_skip!();
        let ctx = egui::Context::default();
        let skin = WowSkin::load(Path::new(&data), &ctx).unwrap();
        skin.apply(&ctx);
        let mut row = Rect::NOTHING;
        let mut footer = (0., 0.);
        let mut step = |events: Vec<egui::Event>, time: f64| {
            let mut result = (false, false, false);
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let r = skin.character_row(ui, "Ada", "等级60 法师", "杜隆塔尔", false);
                        row = r.rect;
                        result = (r.hovered(), r.clicked(), r.double_clicked());
                        ui.horizontal(|ui| {
                            footer.0 = skin.button_width(ui, "进入角色", 160.).rect.width();
                            footer.1 = skin.button_width(ui, "退出", 160.).rect.width();
                        });
                    });
                },
            );
            (result, row.center(), footer)
        };
        let (_, point, widths) = step(vec![], 0.);
        assert_eq!(widths, (160., 160.));
        let (r, _, _) = step(vec![egui::Event::PointerMoved(point)], 0.1);
        assert!(r.0);
        assert!(!r.1 && !r.2);
        let event = |pressed| egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        step(vec![event(true)], 0.2);
        let (r, _, _) = step(vec![event(false)], 0.21);
        assert!(r.1 && !r.2);
        step(vec![event(true)], 0.3);
        let (r, _, _) = step(vec![event(false)], 0.31);
        assert!(r.2);
    }
}

#[cfg(test)]
mod portrait_layout_tests {
    use super::*;
    #[test]
    fn eight_full_rows_fit_between_management_and_equal_footer_buttons() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(450., 800.));
        let l = selector_layout(rect);
        assert_eq!(l.manage.center().x, l.list.center().x);
        assert!(l.logo.bottom() < l.manage.top());
        assert!(l.manage.bottom() < l.list.top());
        assert!(10. + 8. * 60. + 7. * 6. + 12. <= l.list.height());
        assert!(l.list.bottom() < l.enter.top());
        assert_eq!(l.enter.size(), l.exit.size());
        assert!(rect.contains_rect(l.enter) && rect.contains_rect(l.exit));
    }
    #[test]
    fn cover_crops_without_stretching_scene_geometry() {
        let uv = cover_uv(16. / 9., 426. / 776.);
        assert!(uv.min.x > 0. && uv.max.x < 1.);
        assert_eq!(uv.height(), 1.);
        assert!((uv.width() * 16. / 9. - 426. / 776.).abs() < 0.001);
    }
}
