//! Each window camera outputs the already-composited scene, including its alpha.
use bevy::{
    camera::{CameraOutputMode, RenderTarget},
    prelude::*,
    render::render_resource::BlendState,
};

pub(crate) fn install(app: &mut App) {
    app.add_systems(Update, preserve_window_alpha);
}

fn preserve_window_alpha(mut cameras: Query<(&mut Camera, &RenderTarget), Added<Camera3d>>) {
    for (mut camera, target) in &mut cameras {
        if matches!(target, RenderTarget::Window(_)) {
            if let CameraOutputMode::Write { blend_state, .. } = &mut camera.output_mode {
                // None lets Bevy automatically alpha-blend a second camera on this output.
                // Speech shares the scene texture, so blending it again corrupts its alpha.
                *blend_state = Some(BlendState::REPLACE);
            }
        }
    }
}
