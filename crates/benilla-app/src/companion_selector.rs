//! The desktop selector and creator use the native glue stage with a local look.
//! The separate schedule keeps the active desktop actor's snapshot and bake isolated.
use super::*;
#[derive(Resource, Default)]
pub struct CompanionSelectorBackground {
    pub visible: bool,
    pub wrath: bool,
    pub race: Option<u8>,
    pub image: Option<Handle<Image>>,
    pub ready: bool,
    look: Option<GlueLook>,
    death_knight: bool,
    yaw: f32,
    zoom: f32,
}

impl CompanionSelectorBackground {
    /// Keep only the native appearance inputs. Neither the connection nor its credentials
    /// belong to the stage. Create outfits come from the player's local CharStartOutfit.
    pub fn set_avatar(&mut self, a: &serde_json::Value, creating: bool, yaw: f32, zoom: f32) {
        let byte = |key: &str| {
            a[key]
                .as_u64()
                .and_then(|v| u8::try_from(v).ok())
                .unwrap_or_default()
        };
        let race = byte("race");
        let sex = byte("sex");
        let look = if scene_token(race).is_none() || sex > 1 {
            None
        } else if creating {
            Some(GlueLook::Create(CreateLook {
                race,
                sex,
                class: byte("class_id"),
                skin: byte("skin"),
                face: byte("face"),
                hair_style: byte("hair_style"),
                hair_color: byte("hair_color"),
                facial_hair: byte("facial_hair"),
            }))
        } else {
            // Keep the native character selection pose independent of desktop preferences.
            Some(companion_booth::select_look(
                a,
                &crate::companion_renderer::CompanionAppearanceOptions {
                    weapon_carry: crate::companion_renderer::WeaponCarry::Drawn,
                    ..default()
                },
            ))
        };
        let death_knight = byte("class_id") == 6 && a["_wrath_gallery"] == true;
        if look != self.look || self.death_knight != death_knight {
            self.ready = false;
        }
        if look.is_some() {
            self.race = Some(race);
        }
        self.death_knight = death_knight;
        self.look = look;
        self.yaw = yaw;
        self.zoom = zoom.clamp(0., 1.);
    }
}
#[derive(Component)]
pub struct CompanionSelectorWindow;
#[derive(bevy::ecs::schedule::ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
struct CompanionStage;
#[derive(Resource, Default)]
struct StageInputs {
    preview: GluePreview,
    bake: GluePreviewBake,
}
pub fn scene_token(race: u8) -> Option<&'static str> {
    Some(match race {
        1 => "Human",
        11 => "Draenei",
        2 | 8 => "Orc",
        3 | 7 => "Dwarf",
        4 => "NightElf",
        10 => "BloodElf",
        5 => "Scourge",
        6 => "Tauren",
        _ => return None,
    })
}
pub(crate) fn install(app: &mut App) {
    // A chain in Update would permit pet systems (including the equipment FX reader)
    // to run between the two resource swaps. Finish all avatar work before staging.
    let mut pass = Schedule::new(CompanionStage);
    pass.set_executor_kind(bevy::ecs::schedule::ExecutorKind::SingleThreaded);
    app.add_schedule(pass);
    app.world_mut()
        .resource_mut::<bevy::app::MainScheduleOrder>()
        .insert_after(Update, CompanionStage);
    app.init_resource::<CompanionSelectorBackground>()
        .init_resource::<StageInputs>()
        .init_resource::<PortraitImages>()
        .init_resource::<Booths>()
        .init_resource::<BoothLight>()
        .add_systems(Startup, setup)
        .add_systems(
            CompanionStage,
            (
                enter_stage,
                crate::entities::companion_stage_builders().run_if(
                    |preview: Res<GluePreview>, bake: Res<GluePreviewBake>| {
                        preview.look != bake.look
                    },
                ),
                glue_booth::sync_glue_scene,
                glue_booth::sync_glue_booth,
                frame_face,
                glue_booth::sync_glue_ffx,
                glue_booth::pillarbox_glue_scene,
                glue_booth::pace_glue_clock,
                leave_stage,
            )
                .chain(),
        );
}
fn setup(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut portraits: ResMut<PortraitImages>,
    mut booths: ResMut<Booths>,
    mut state: ResMut<CompanionSelectorBackground>,
    mut light: ResMut<BoothLight>,
    device: Res<bevy::render::renderer::RenderDevice>,
    queue: Res<bevy::render::renderer::RenderQueue>,
) {
    let blob = super::light::studio_light();
    let buffer = blob.create(&device, "companion_selector_light");
    blob.write(&queue, &buffer);
    light.studio.buffer = Some(buffer);
    glue_booth::spawn_glue_booth(&mut commands, &mut images, &mut portraits, &mut booths);
    state.image = booths.0.get(GLUE_SLOT).map(|b| b.target.clone());
}
fn enter_stage(
    state: Res<CompanionSelectorBackground>,
    mut saved: ResMut<StageInputs>,
    mut preview: ResMut<GluePreview>,
    mut bake: ResMut<GluePreviewBake>,
) {
    let token = state.visible.then(|| {
        if state.death_knight && state.look.is_some() {
            "DeathKnight"
        } else {
            state.race.and_then(scene_token).unwrap_or("MainMenu")
        }
    });
    let path = token.map(|t| format!("Interface\\Glues\\Models\\UI_{t}\\UI_{t}.mdx"));
    saved.preview.scene = path.as_deref().map(GlueSceneFile::new);
    saved.preview.camera = path.map(|file| benilla_ui::widget::InstalledCamera { file, index: 0 });
    saved.preview.look = state.look.filter(|_| state.visible);
    saved.preview.fog = None;
    if let Some(GlueLook::Create(look)) = saved.preview.look {
        saved.preview.show_create(look.race, look);
    }
    saved.preview.yaw = state.yaw;
    saved.preview.hidden = token.is_none();
    // Separate input banks keep the desktop appearance untouched.
    std::mem::swap(&mut *preview, &mut saved.preview);
    std::mem::swap(&mut *bake, &mut saved.bake);
}
/// Companion-only optical zoom. The scene resets its authored camera on each tick.
/// Aim at the selected model's actual head anchor so gnomes and tauren share a control.
fn frame_face(
    state: Res<CompanionSelectorBackground>,
    preview: Res<GluePreview>,
    bake: Res<GluePreviewBake>,
    booths: Res<Booths>,
    creatures: Option<Res<Creatures>>,
    roots: Query<&Transform, Without<BoothCam>>,
    mut cameras: Query<(&BoothCam, &mut Transform, &mut Projection)>,
) {
    // Leave room for the name field on the Wrath stages.
    let fit_body = state.wrath;
    if (!fit_body && state.zoom <= 0.) || preview.look.is_none() || preview.look != bake.look {
        return;
    }
    let Some(anchors) = creatures.and_then(|c| c.display_anchors(bake.display_id)) else {
        return;
    };
    let Some(root) = booths.0.get(GLUE_SLOT).and_then(|b| roots.get(b.root).ok()) else {
        return;
    };
    let head = anchors.head.unwrap_or(Vec3::Y * anchors.pivot_height);
    let target = root.transform_point(head);
    for (slot, mut camera, mut projection) in &mut cameras {
        if slot.0 != GLUE_SLOT {
            continue;
        }
        let Projection::Perspective(lens) = &mut *projection else {
            continue;
        };
        let distance = camera.translation.distance(target);
        if distance < 0.1 {
            continue;
        }
        if fit_body {
            // Wrath stages seat different rigs on the same attachment. Keep the
            // feet above the name field and the head inside the top margin.
            let feet = root.translation;
            let body_height = ((target.y - feet.y) * 1.16).clamp(1.55, 3.8);
            let center = feet + Vec3::Y * (body_height * 0.43);
            let range = camera.translation.distance(center).max(0.1);
            camera.rotation = camera.looking_at(center, Vec3::Y).rotation;
            lens.fov = 2. * (body_height / (1.42 * range)).atan();
        }
        let close = camera.looking_at(target, Vec3::Y);
        let height = (head.y * 0.55).clamp(0.6, 1.4);
        let face_fov = 2. * (0.5 * height / distance).atan();
        camera.rotation = camera.rotation.slerp(close.rotation, state.zoom);
        lens.fov += (face_fov - lens.fov) * state.zoom;
    }
}

fn leave_stage(
    mut saved: ResMut<StageInputs>,
    mut preview: ResMut<GluePreview>,
    mut bake: ResMut<GluePreviewBake>,
    mut state: ResMut<CompanionSelectorBackground>,
    assets: Res<AssetServer>,
    models: Res<Assets<benilla_assets::M2Model>>,
    mut cameras: Query<(&BoothCam, &mut Camera)>,
) {
    state.ready = preview.look == bake.look
        && preview
            .scene
            .as_ref()
            .and_then(|file| assets.get_handle::<benilla_assets::M2Model>(file.url().to_owned()))
            .is_some_and(|h| models.contains(&h));
    for (slot, mut camera) in &mut cameras {
        if slot.0 == GLUE_SLOT {
            camera.is_active = state.visible;
        }
    }
    std::mem::swap(&mut *preview, &mut saved.preview);
    std::mem::swap(&mut *bake, &mut saved.bake);
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn outfit_and_equipment_are_driven_by_distinct_inputs() {
        let mut stage = CompanionSelectorBackground::default();
        let appearance = serde_json::json!({
            "race": 4, "sex": 1, "class_id": 11, "skin": 3, "face": 2, "hair_color": 4,
            "hair_style": 5, "facial_hair": 6,
            "equipment": [{"slot": 15, "display_id": 123, "inventory_type": 17}]
        });
        stage.set_avatar(&appearance, true, 0., 0.);
        let Some(GlueLook::Create(look)) = stage.look else {
            panic!("missing creation body")
        };
        assert_eq!(
            look,
            CreateLook {
                race: 4,
                sex: 1,
                class: 11,
                skin: 3,
                face: 2,
                hair_style: 5,
                hair_color: 4,
                facial_hair: 6
            }
        );
        stage.ready = true;
        stage.set_avatar(&appearance, true, 0.5, 1.);
        assert!(stage.ready, "camera controls should not force a rebake");
        stage.set_avatar(&appearance, false, 0., 0.);
        assert!(!stage.ready);
        let Some(GlueLook::Select(look)) = stage.look else {
            panic!("missing roster body")
        };
        assert_eq!(look.equipment[15].display_id, 123);
        assert_eq!(look.equipment[15].inventory_type, 17);
        stage.set_avatar(&serde_json::Value::Null, false, 0., 0.);
        assert!(stage.look.is_none());
    }

    #[test]
    fn stock_race_remaps() {
        assert_eq!(scene_token(8), Some("Orc"));
        assert_eq!(scene_token(7), Some("Dwarf"));
        assert_eq!(scene_token(5), Some("Scourge"));
        assert_eq!(scene_token(10), Some("BloodElf"));
        assert_eq!(scene_token(11), Some("Draenei"));
        assert_eq!(scene_token(0), None);
    }
}

#[cfg(test)]
mod isolation_tests {
    use super::*;
    fn restore_inputs(
        mut saved: ResMut<StageInputs>,
        mut preview: ResMut<GluePreview>,
        mut bake: ResMut<GluePreviewBake>,
    ) {
        std::mem::swap(&mut *preview, &mut saved.preview);
        std::mem::swap(&mut *bake, &mut saved.bake);
    }
    #[test]
    fn background_inputs_never_replace_the_pet_inputs() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<StageInputs>()
            .init_resource::<GluePreview>()
            .init_resource::<GluePreviewBake>()
            .insert_resource(CompanionSelectorBackground {
                visible: true,
                race: Some(8),
                ..default()
            });
        app.world_mut().resource_mut::<GluePreview>().yaw = 1.25;
        app.world_mut().resource_mut::<GluePreviewBake>().revision = 42;
        app.add_systems(
            Update,
            (
                enter_stage,
                |preview: Res<GluePreview>, bake: Res<GluePreviewBake>| {
                    assert!(preview.scene.as_ref().unwrap().path().contains("UI_Orc"));
                    assert!(preview.look.is_none());
                    assert_eq!(bake.revision, 0);
                },
                restore_inputs,
            )
                .chain(),
        );
        app.update();
        assert_eq!(app.world().resource::<GluePreview>().yaw, 1.25);
        assert_eq!(app.world().resource::<GluePreviewBake>().revision, 42);
    }
}
