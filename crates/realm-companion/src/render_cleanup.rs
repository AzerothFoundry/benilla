//! Release inactive camera outputs before DX12 reconfigures a window swapchain.
use bevy::{
    prelude::*,
    render::{
        camera::ExtractedCamera,
        view::{window::create_surfaces, ViewTarget},
        Render, RenderApp, RenderSystems,
    },
};

pub(crate) fn install(app: &mut App) {
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        render.add_systems(
            Render,
            release_inactive_view_targets
                .in_set(RenderSystems::ManageViews)
                .before(create_surfaces),
        );
    }
}

// Inactive camera extraction drops ExtractedCamera, but leaves ViewTarget behind. Bevy's
// resize cleanup only visits extracted cameras, missing these retained swapchain views.
fn release_inactive_view_targets(
    mut commands: Commands,
    stale: Query<Entity, (With<ViewTarget>, Without<ExtractedCamera>)>,
) {
    for entity in &stale {
        commands.entity(entity).remove::<ViewTarget>();
    }
}
