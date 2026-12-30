use crate::{presentation, CompanionFrame, Interaction, Poller, SkinState, UiPage, UiState};
use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts};
use std::sync::atomic::Ordering;
fn button(ui: &mut egui::Ui, skin: &Option<crate::skin::WowSkin>, label: &str) -> egui::Response {
    if let Some(skin) = skin {
        skin.button(ui, label)
    } else {
        ui.button(label)
    }
}
pub(crate) fn sized_button(
    ui: &mut egui::Ui,
    skin: &Option<crate::skin::WowSkin>,
    label: &str,
    width: f32,
) -> egui::Response {
    if let Some(skin) = skin {
        skin.button_width(ui, label, width)
    } else {
        ui.add_sized([width, 28.], egui::Button::new(label))
    }
}
fn checkbox(
    ui: &mut egui::Ui,
    skin: &Option<crate::skin::WowSkin>,
    value: &mut bool,
    label: &str,
) -> egui::Response {
    if let Some(skin) = skin {
        skin.checkbox(ui, value, label)
    } else {
        ui.checkbox(value, label)
    }
}
fn fps_control(
    ui: &mut egui::Ui,
    skin: &Option<crate::skin::WowSkin>,
    label: &str,
    value: &mut u32,
) {
    ui.horizontal(|ui| {
        ui.label(label);
        let mut f = *value as f32;
        let r = if let Some(skin) = skin {
            skin.value_slider(ui, &mut f, 2., 120.)
        } else {
            ui.add(egui::Slider::new(&mut f, 2.0..=120.0).show_value(false))
        };
        if r.changed() {
            *value = f.round() as u32;
        }
        let id = ui.id().with(label);
        let focused = ui.ctx().memory(|m| m.has_focus(id));
        let mut text = if focused {
            ui.data_mut(|d| d.get_temp::<String>(id))
                .unwrap_or_else(|| value.to_string())
        } else {
            value.to_string()
        };
        let r = ui.add(
            egui::TextEdit::singleline(&mut text)
                .id(id)
                .desired_width(50.),
        );
        if r.changed() {
            if let Ok(n) = text.parse::<u32>() {
                *value = n.clamp(2, 120);
            }
        }
        ui.data_mut(|d| d.insert_temp(id, text));
        ui.label("FPS");
    });
}
fn section(ui: &mut egui::Ui, label: &str) {
    ui.add_space(12.);
    ui.separator();
    ui.label(
        egui::RichText::new(label)
            .color(crate::skin::GOLD)
            .size(19.),
    );
}
enum Action {
    Create,
    Preferences,
    Import,
    Enter(String),
    Manage,
    Save,
    SelectRole,
    Navigate(crate::SelectorNavigation),
    SaveRoles,
    ConfirmRemoval,
    CancelRoles,
    Add,
    Remove,
    Close,
    Exit,
    Restart,
}
#[allow(clippy::too_many_arguments)] // Bevy system inputs
pub fn settings_ui(
    mut contexts: EguiContexts,
    mut state: ResMut<UiState>,
    skin: Res<SkinState>,
    poller: Res<Poller>,
    mut frame: ResMut<CompanionFrame>,
    mut reveal: ResMut<presentation::Reveal>,
    mut interaction: ResMut<Interaction>,
    mut exit: MessageWriter<AppExit>,
    mut resolver: ResMut<crate::names::NameResolver>,
    mut selector: Option<ResMut<benilla_app::companion_renderer::CompanionSelectorBackground>>,
) -> Result {
    if let Some(selector) = selector.as_deref_mut() {
        selector.visible = state.open && matches!(state.page, UiPage::Selector | UiPage::Create);
    }
    if !state.open {
        return Ok(());
    }
    let scene = selector
        .as_ref()
        .and_then(|s| s.image.clone())
        .map(|image| contexts.add_image(bevy_egui::EguiTextureHandle::Strong(image)));
    let state = &mut *state;
    if let Some(saved) = state.hall.finish(&state.path, &state.settings) {
        state.settings.connections = saved.connections;
        state.settings.selected_connection_id = saved.selected_connection_id;
        state.settings.status_url = saved.status_url;
        state.draft = state.settings.clone();
    }
    if state
        .hall
        .arriving
        .as_ref()
        .is_some_and(|(_, start)| start.elapsed().as_millis() >= 680)
    {
        let (id, _) = state.hall.arriving.take().unwrap();
        state.hall.character = crate::guest::initial();
        match state.activate(&id, &poller, &mut frame, &mut reveal, &mut interaction) {
            Ok(()) => {
                state.hall.welcome = true;
                return Ok(());
            }
            Err(e) => {
                state.page = UiPage::Selector;
                state.message = e
            }
        }
    }
    resolver.set_data_dir(state.asset_dir());
    let ctx = contexts.ctx_mut()?;
    let mut action = None;
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.inner_margin(24))
        .show(ctx, |ui| {
            if state.page!=UiPage::Create {
                if let Some(s)=&skin.value{s.paint_frame(ui,ui.max_rect().expand(24.));}
            }
            if state.page==UiPage::Create{
                if crate::creator::show(ui,&mut state.hall,&state.path,&skin.value,selector.as_deref_mut(),scene){action=Some(Action::CancelRoles)}
            }else if state.page==UiPage::Selector {
                let outer=ui.max_rect().expand(24.);
                let panel=egui::Rect::from_min_max(egui::pos2(outer.right()-450.,outer.top()),outer.max);
                let stage=egui::Rect::from_min_max(outer.min+egui::vec2(33.,36.),egui::pos2(panel.left(),outer.bottom()-110.));
                let mut appearance=serde_json::Value::Null;
                let mut caption=String::from("欢迎来到月影大厅");
                let mut sub=String::from("创建你的第一位旅伴，无需注册。");
                if let Some(c)=state.draft.active_connection(){
                    let profile=resolver.profile(&state.path,&c.id,&c.status_url);
                    let key=ui.id().with(("selector-look",crate::settings::cache_identity(&c.id,&c.status_url)));
                    appearance=profile.appearance.clone();
                    if !appearance.is_object(){
                        appearance=ui.data_mut(|d|d.get_temp::<serde_json::Value>(key)).unwrap_or_else(||{
                            let v=crate::settings::Settings::load_cached_appearance_for(&state.path,&crate::settings::cache_identity(&c.id,&c.status_url)).ok().flatten().map(|cache|cache.appearance).unwrap_or_default();
                            ui.data_mut(|d|d.insert_temp(key,v.clone()));v
                        });
                    }
                    caption=format!("{}    {}",state.cached_names.get(&c.id).unwrap_or(&c.name),profile.description());
                    sub=format!("{}   ·   {}",profile.location.as_deref().unwrap_or("地区未知"),profile.activity.as_deref().unwrap_or("拖动旋转，双击切换面部"));
                }
                let race=appearance["race"].as_u64().and_then(|n|u8::try_from(n).ok());
                if let Some(sel)=selector.as_deref_mut(){
                    sel.race=race;
                    crate::preview::show(ui,stage,scene,sel,&appearance,false);
                }
                ui.painter().rect_stroke(stage,2.,(1.,egui::Color32::from_rgb(156,119,65)),egui::StrokeKind::Outside);
                for (offset,text,size,color) in [(29.,caption,21.,crate::skin::GOLD),(60.,sub,16.,egui::Color32::LIGHT_GRAY)]{
                    ui.painter().text(stage.center_bottom()+egui::vec2(0.,offset),egui::Align2::CENTER_CENTER,text,egui::FontId::proportional(size),color);
                }
                if let Some(s)=&skin.value{s.paint_selector(ui,panel,race,None);}
                if !ctx.wants_keyboard_input() {
                    let direction=ctx.input(|i|if i.key_pressed(egui::Key::ArrowDown)||i.key_pressed(egui::Key::ArrowRight){1}else if i.key_pressed(egui::Key::ArrowUp)||i.key_pressed(egui::Key::ArrowLeft){-1}else{0});
                    if direction!=0 {let ids:Vec<_>=state.draft.connections.iter().map(|c|c.id.clone()).collect();if !ids.is_empty(){let current=ids.iter().position(|id|Some(id)==state.draft.selected_connection_id.as_ref()).unwrap_or(0);let next=(current as isize+direction).rem_euclid(ids.len() as isize) as usize;let _=state.draft.select_connection(&ids[next]);}}
                    if ctx.input(|i|i.key_pressed(egui::Key::Enter)){if let Some(id)=state.draft.selected_connection_id.clone(){action=Some(Action::Enter(id));}}
                }
                let layout=crate::skin::selector_layout(panel);
                if !state.draft.connections.is_empty(){ui.scope_builder(egui::UiBuilder::new().max_rect(layout.manage.expand2(egui::vec2(90.,0.))),|ui|ui.horizontal(|ui|{
                    if sized_button(ui,&skin.value,"创建角色",165.).clicked(){action=Some(Action::Create)}
                    if sized_button(ui,&skin.value,"管理角色",165.).clicked(){action=Some(Action::Manage)}
                }));}
                for c in &state.draft.connections{resolver.request(&c.id,&c.status_url);}
                let selected=state.draft.selected_connection_id.clone();
                ui.scope_builder(egui::UiBuilder::new().max_rect(layout.list),|ui|{
                    egui::Frame::NONE.inner_margin(egui::Margin{left:0,right:0,top:10,bottom:12}).show(ui,|ui|{
                    let scroll=egui::ScrollArea::vertical().id_salt("portrait-role-list").min_scrolled_height(522.).max_height(522.).auto_shrink([false,false]).show(ui,|ui|{
                        ui.spacing_mut().item_spacing.y=6.;
                        for c in state.draft.connections.clone(){
                            let name=state.cached_names.get(&c.id).unwrap_or(&c.name);
                            let profile=resolver.profile(&state.path,&c.id,&c.status_url).clone();
                            let binding=state.hall.binding(&state.path,&c.status_url).label();
                            let r=if let Some(skin)=&skin.value{skin.character_row(ui,name,&format!("{}    {}",profile.description(),binding),profile.location.as_deref().unwrap_or("地区未知"),selected.as_ref()==Some(&c.id))}else{ui.add_sized([340.,60.],egui::Button::new(name).selected(selected.as_ref()==Some(&c.id)))};
                            if r.clicked(){let _=state.draft.select_connection(&c.id);}
                            if r.double_clicked(){action=Some(Action::Enter(c.id.clone()));}

                        }
                        if state.draft.connections.is_empty(){
                            ui.add_space(106.);
                            ui.vertical_centered(|ui|{
                                ui.heading(egui::RichText::new("开始你的冒险").color(crate::skin::GOLD));
                                ui.add_space(14.);
                                if sized_button(ui,&skin.value,"创建新角色",232.).clicked(){action=Some(Action::Create)}
                                if sized_button(ui,&skin.value,"导入已有角色",232.).clicked(){action=Some(Action::Import)}
                                if sized_button(ui,&skin.value,"登录月影大厅",232.).clicked(){if let Err(e)=crate::guest::browse(""){state.message=e}}
                                ui.add_space(18.);
                                ui.label("已有账号？登录后复制角色地址，");
                                ui.label("再选择「导入已有角色」。");
                            });
                        }
                    });
                    if let Some(skin)=&skin.value{skin.scroll_art(ui,scroll.inner_rect,scroll.content_size,scroll.state.offset);}
                    });
                });
                if selected.is_none(){
                    if ui.scope_builder(egui::UiBuilder::new().max_rect(layout.enter),|ui|sized_button(ui,&skin.value,"桌宠设置",160.)).inner.clicked(){action=Some(Action::Preferences)}
                }else{
                let enter=ui.scope_builder(egui::UiBuilder::new().max_rect(layout.enter),|ui|ui.add_enabled_ui(selected.is_some(),|ui|sized_button(ui,&skin.value,"进入角色",160.)).inner).inner;
                if enter.clicked(){if let Some(id)=selected{action=Some(Action::Enter(id));}}}
                if ui.scope_builder(egui::UiBuilder::new().max_rect(layout.exit),|ui|sized_button(ui,&skin.value,"退出",160.)).inner.on_hover_text("关闭应用").clicked(){action=Some(Action::Exit);}
            } else if state.page==UiPage::Management {
                ui.heading(egui::RichText::new("管理角色").color(crate::skin::GOLD).size(25.));
                ui.label("添加或修改角色连接；保存不会切换当前桌宠。");
                let scroll=egui::ScrollArea::vertical().id_salt("role-management-scroll").max_height((ui.available_height()-65.).max(120.)).auto_shrink([false,false]).show(ui,|ui|{

                ui.horizontal(|ui| {
                    let label = state
                        .draft
                        .active_connection()
                        .map(|c| c.name.clone())
                        .unwrap_or_else(|| "请选择连接".into());
                    egui::ComboBox::from_id_salt("connections")
                        .width(260.0)
                        .selected_text(label)
                        .show_ui(ui, |ui| {
                            for c in state.draft.connections.clone() {
                                if ui
                                    .selectable_label(
                                        state.draft.selected_connection_id.as_ref() == Some(&c.id),
                                        &c.name,
                                    )
                                    .clicked()
                                {
                                    let _ = state.draft.select_connection(&c.id);
                                }
                            }
                        });
                    if button(ui, &skin.value, "添加角色").clicked() {
                        action = Some(Action::Add);
                    }
                    if button(ui, &skin.value, "移除角色").on_hover_text("只移除连接，不会删除游戏角色").clicked() {
                        action = Some(Action::Remove);
                    }
                });
                if let Some(id) = state.draft.selected_connection_id.clone() {
                    if let Some(c) = state.draft.connections.iter_mut().find(|c| c.id == id) {
                        ui.label(format!(
                            "角色：{}",
                            if c.name.is_empty() {
                                "获取中…"
                            } else {
                                &c.name
                            }
                        ));
                        ui.label("只读角色地址（请勿公开）");
                        ui.horizontal(|ui|{
                            let response=ui.add(egui::TextEdit::singleline(&mut c.status_url).password(true).hint_text("粘贴角色地址").desired_width((ui.available_width()-120.).max(180.)));
                            if response.changed(){c.name=crate::settings::provisional_name(&c.status_url);}
                            if response.lost_focus(){resolver.request(&c.id,&c.status_url);}
                            let testing=matches!(resolver.test_status(&c.id,&c.status_url),Some(crate::names::ConnectionTest::Testing));
                            if ui.add_enabled_ui(!testing,|ui|button(ui,&skin.value,if testing{"测试中…"}else{"测试连接"})).inner.clicked(){resolver.test_connection(&c.id,&c.status_url);}
                        });
                        if !c.status_url.is_empty(){
                            ui.horizontal(|ui|{
                                if button(ui,&skin.value,"复制角色地址").clicked(){ui.ctx().copy_text(c.status_url.clone());state.message="已复制只读地址，请勿公开。".into()}
                                if button(ui,&skin.value,"打开月影大厅").clicked(){if let Err(e)=crate::guest::browse(""){state.message=e}}
                            });
                            binding_panel(ui,&skin.value,&mut state.hall,&state.path,&c.status_url);
                        }
                        if let Some(status)=resolver.test_status(&c.id,&c.status_url){
                            let (color,text)=match status{
                                crate::names::ConnectionTest::Testing=>(crate::skin::GOLD,"正在测试连接…".to_owned()),
                                crate::names::ConnectionTest::Passed{character,online}=>(egui::Color32::from_rgb(64,220,96),format!("连接成功：{character}{}",match online{Some(true)=>"（角色在线）",Some(false)=>"（角色离线）",None=>""})),
                                crate::names::ConnectionTest::Failed(error)=>(egui::Color32::LIGHT_RED,format!("连接失败：{error}")),
                            };ui.colored_label(color,text);
                        }
                    }
                }
                });
                if let Some(skin)=&skin.value{skin.scroll_art(ui,scroll.inner_rect,scroll.content_size,scroll.state.offset);}
                ui.separator();ui.horizontal(|ui|{
                    if button(ui,&skin.value,"保存并返回").clicked(){action=Some(Action::SaveRoles);}
                    if button(ui,&skin.value,"取消").clicked(){action=Some(Action::CancelRoles);}
                });
            } else {
                ui.heading(egui::RichText::new("设置").color(crate::skin::GOLD).size(25.));
                ui.add_space(10.);
                ui.horizontal(|ui|{
                    ui.label(format!("当前角色：{}",frame.0["character"].as_str().unwrap_or("未连接")));
                    if button(ui,&skin.value,"选择角色").clicked(){action=Some(Action::SelectRole);}
                });
                cache_controls(ui, &skin.value, state);
                let settings_scroll=egui::ScrollArea::vertical().id_salt("settings-management-scroll").max_height((ui.available_height()-65.).max(120.)).auto_shrink([false,false]).show(ui,|ui|{
                section(ui,"显示与性能");
                checkbox(ui,&skin.value,&mut state.draft.power_saving_idle,"自定义省电待机");
                ui.add_enabled_ui(state.draft.power_saving_idle,|ui|fps_control(ui,&skin.value,"待机帧率",&mut state.draft.idle_fps));
                fps_control(ui,&skin.value,"活动帧率",&mut state.draft.active_fps);
                ui.small("修改立即预览，保存后保留。建议待机10–15、活动30–60；越高越耗电。");
                ui.small("鼠标靠近、动作或特效使用活动档。关闭自定义待机恢复20帧，睡眠10帧。");
                ui.small("这是刷新目标，并非严格上限；受垂直同步、硬件性能和窗口事件影响。");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label("显示比例");
                    if let Some(skin)=&skin.value{skin.scale_slider(ui,&mut state.draft.scale_percent);}else{ui.add(egui::Slider::new(&mut state.draft.scale_percent,25.0..=400.0).show_value(false));}
                    let id=ui.id().with("scale-percent-input");
                    let focused=ui.ctx().memory(|m|m.has_focus(id));
                    let mut value=if focused{ui.data_mut(|d|d.get_temp::<String>(id)).unwrap_or_else(||format!("{:.0}",state.draft.scale_percent))}else{format!("{:.0}",state.draft.scale_percent)};
                    let response=ui.add(egui::TextEdit::singleline(&mut value).id(id).desired_width(50.));
                    if response.changed(){if let Ok(v)=value.parse::<f32>(){if v.is_finite(){state.draft.scale_percent=v.clamp(25.,400.);}}}
                    ui.data_mut(|d|d.insert_temp(id,value));
                    ui.label("%");
                });
                if button(ui, &skin.value, "恢复 100%（角色面板基准）").clicked() {
                    state.draft.scale_percent = 100.0;
                }
                ui.horizontal(|ui| {
                    if let Some(skin) = &skin.value {
                        skin.checkbox(ui, &mut state.draft.always_on_top, "始终置顶");
                    } else {
                        ui.checkbox(&mut state.draft.always_on_top, "始终置顶");
                    }
                });
                #[cfg(target_os = "macos")]
                ui.horizontal(|ui| {
                    ui.label("显示范围");
                    ui.radio_value(&mut state.draft.all_desktops, true, "所有桌面");
                    ui.radio_value(&mut state.draft.all_desktops, false, "仅启动桌面");
                });
                section(ui,"外观与特效");
                ui.label(egui::RichText::new("外观显示").color(crate::skin::GOLD));
                egui::Grid::new("visible-equipment-slots").num_columns(4).spacing([12.,3.]).show(ui,|ui|{
                    for(index,(slot,label))in crate::settings::VISIBLE_EQUIPMENT_SLOTS.iter().enumerate(){
                        let source=match *slot{0=>frame.0["appearance"]["hide_helm"].as_bool()!=Some(true),14=>frame.0["appearance"]["hide_cloak"].as_bool()!=Some(true),_=>true};
                        let override_value=if *slot==0{state.draft.show_helm}else{state.draft.equipment_visibility.get(slot).copied()};let mut visible=override_value.unwrap_or(source);
                        let r=if let Some(skin)=&skin.value{skin.checkbox(ui,&mut visible,label)}else{ui.checkbox(&mut visible,*label)};
                        if r.changed(){if *slot==0{state.draft.show_helm=Some(visible);}else{state.draft.equipment_visibility.insert(*slot,visible);}}
                        r.on_hover_text("只改变桌宠外观，不修改游戏装备。没有装备时不会凭空生成模型。");
                        if(index+1)%4==0{ui.end_row();}
                    }
                });
                ui.horizontal(|ui|{
                    if button(ui,&skin.value,"全部显示").clicked(){state.draft.set_equipment_visibility(Some(true));}
                    if button(ui,&skin.value,"全部隐藏").clicked(){state.draft.set_equipment_visibility(Some(false));}
                    if button(ui,&skin.value,"遵循游戏").clicked(){state.draft.set_equipment_visibility(None);}
                });

                ui.horizontal(|ui| {
                    ui.label("视觉效果");
                    let spell = if let Some(skin) = &skin.value {
                        skin.checkbox(ui, &mut state.draft.show_spell_effects, "法术")
                    } else {
                        ui.checkbox(&mut state.draft.show_spell_effects, "法术")
                    };
                    spell.on_hover_text(
                        "法术视觉效果；不影响角色动作、坐下、吃喝以及杯子和食物模型。",
                    );
                    let enchant = if let Some(skin) = &skin.value {
                        skin.checkbox(ui, &mut state.draft.show_enchant_effects, "附魔")
                    } else {
                        ui.checkbox(&mut state.draft.show_enchant_effects, "附魔")
                    };
                    enchant.on_hover_text("目前仅保存偏好，待附魔特效适配后生效。");
                    let equipment = if let Some(skin) = &skin.value {
                        skin.checkbox(ui, &mut state.draft.show_equipment_effects, "装备")
                    } else {
                        ui.checkbox(&mut state.draft.show_equipment_effects, "装备")
                    };
                    equipment.on_hover_text("装备自带的发光、粒子等效果，不隐藏装备外观。");
                });
                section(ui,"互动与声音");
                checkbox(ui,&skin.value,&mut state.draft.show_speech_bubble,"显示表情气泡");
                checkbox(ui,&skin.value,&mut state.draft.play_emote_sounds,"播放表情声音（游戏原声）");
                ui.small("部分动作没有原声；对白是桌宠本地短句，不是语音字幕。");
                section(ui,"连接状态");
                ui.label(&state.connection);
                });
                if let Some(skin)=&skin.value{skin.scroll_art(ui,settings_scroll.inner_rect,settings_scroll.content_size,settings_scroll.state.offset);}
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if button(ui, &skin.value, "保存").clicked() {
                        action = Some(Action::Save);
                    }
                    if (state.settings.data_dir != state.active_data_dir || state.cache.restart_needed()) && !state.cache.busy() && !state.preferences_changed()
                        && button(ui, &skin.value, "重新启动").clicked()
                    {
                        action = Some(Action::Restart);
                    }
                    if button(ui, &skin.value, "取消").clicked() {
                        action = Some(Action::Close);
                    }
                });            }
            if let Some(error) = &skin.error {
                ui.add_space(8.0);
                ui.label(egui::RichText::new(format!("界面素材未加载：{error}")).color(egui::Color32::LIGHT_RED));
            }
            if !state.message.is_empty() && state.page==UiPage::Selector {
                ui.painter().text(egui::pos2(300.,ui.max_rect().bottom()-9.),egui::Align2::CENTER_CENTER,&state.message,egui::FontId::proportional(14.),egui::Color32::LIGHT_RED);
            } else if !state.message.is_empty() {
                ui.add_space(8.0);
                ui.label(egui::RichText::new(&state.message).color(crate::skin::GOLD));
            }
        });
    if state.pending_select {
        let response = egui::Modal::new(egui::Id::new("unsaved-settings-role-navigation"))
            .frame(egui::Frame::NONE.inner_margin(20.))
            .show(ctx, |ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(460., 140.),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        if let Some(skin) = &skin.value {
                            skin.paint_frame(ui, ui.max_rect().expand(20.));
                        }
                        ui.heading(egui::RichText::new("有未保存的修改").color(crate::skin::GOLD));
                        ui.label("选择角色前，是否保存当前设置？");
                        ui.add_space(10.);
                        ui.horizontal(|ui| {
                            if button(ui, &skin.value, "保存并继续").clicked() {
                                action = Some(Action::Navigate(crate::SelectorNavigation::Save));
                            }
                            if button(ui, &skin.value, "放弃修改").clicked() {
                                action = Some(Action::Navigate(crate::SelectorNavigation::Discard));
                            }
                            if button(ui, &skin.value, "继续设置").clicked() {
                                action = Some(Action::Navigate(crate::SelectorNavigation::Stay));
                            }
                        });
                    },
                );
            });
        if response.should_close() && action.is_none() {
            action = Some(Action::Navigate(crate::SelectorNavigation::Stay));
        }
    }
    if state.confirm_removal {
        let response = egui::Modal::new(egui::Id::new("lost-guest-warning"))
            .frame(
                egui::Frame::window(&ctx.style())
                    .fill(egui::Color32::from_rgb(31, 23, 18))
                    .inner_margin(24.),
            )
            .show(ctx, |ui| {
                ui.set_width(435.);
                ui.heading("要移除未绑定的角色吗？");
                ui.label("移除或替换地址后，可能无法找回未绑定的角色。建议先取消修改并绑定账号。");
                ui.horizontal(|ui| {
                    if button(ui, &skin.value, "保留角色").clicked() {
                        state.confirm_removal = false;
                    }
                    if button(ui, &skin.value, "仍然保存").clicked() {
                        state.confirm_removal = false;
                        action = Some(Action::ConfirmRemoval);
                    }
                });
            });
        if response.should_close() {
            state.confirm_removal = false;
        }
    }
    match action {
        Some(Action::Preferences) => state.open_settings(false),
        Some(Action::SelectRole) => state.request_selector(),
        Some(Action::Navigate(choice)) => {
            if let Err(e) = state.finish_selector_request(choice) {
                state.message = e;
            }
        }
        Some(Action::Enter(id)) => {
            if let Err(e) = state.activate(&id, &poller, &mut frame, &mut reveal, &mut interaction)
            {
                state.message = e;
            }
        }
        Some(Action::Create) => {
            state.message.clear();
            if state.resources_ready && state.settings.data_dir == state.active_data_dir {
                state.hall.open(&state.path);
                state.page = UiPage::Create;
            } else {
                state.open_settings(false);
                state.message = "请先设置资源目录并重启，再创建角色。".into();
            }
        }
        Some(Action::Manage | Action::Import) => {
            state.message.clear();
            state.hall.error.clear();
            state.page = UiPage::Management;
            if matches!(action, Some(Action::Import)) {
                add_blank(&mut state.draft)
            }
        }
        Some(Action::SaveRoles)
            if state
                .hall
                .removed_guest(&state.path, &state.settings, &state.draft) =>
        {
            state.confirm_removal = true;
        }
        Some(Action::SaveRoles | Action::ConfirmRemoval) => {
            if let Err(e) = state.save_roles() {
                state.message = e;
            } else {
                for c in &state.draft.connections {
                    resolver.request(&c.id, &c.status_url);
                }
            }
        }
        Some(Action::CancelRoles) => {
            state.message.clear();
            state.open_settings(true);
        }
        Some(Action::Add) => {
            add_blank(&mut state.draft);
            state.message.clear();
        }
        Some(Action::Remove) => {
            if let Some(id) = state.draft.selected_connection_id.clone() {
                state.draft.remove_connection(&id);
            }
        }
        Some(Action::Save) => {
            if let Err(e) = state.save_preferences() {
                state.message = e;
            }
        }
        Some(Action::Close) => {
            if state.active_url.is_empty() {
                exit.write(AppExit::Success);
            } else {
                state.open = false;
                state.page = UiPage::Settings;
            }
        }
        Some(Action::Exit) => {
            exit.write(AppExit::Success);
        }
        Some(Action::Restart) => {
            state.restart_requested.store(true, Ordering::Relaxed);
            exit.write(AppExit::Success);
        }
        None => {}
    }
    Ok(())
}

fn cache_controls(ui: &mut egui::Ui, skin: &Option<crate::skin::WowSkin>, state: &mut UiState) {
    section(ui, "资源管理");
    let cache = &mut state.cache;
    let source = ui.add_enabled(
        !cache.busy() && !cache.confirm_clear,
        egui::TextEdit::singleline(&mut state.draft.data_dir)
            .hint_text("粘贴原游戏 Data 文件夹的完整路径")
            .desired_width(f32::INFINITY),
    );
    let changed = state.draft.data_dir != state.settings.data_dir;
    let empty = state.draft.data_dir.trim().is_empty();
    ui.colored_label(
        if cache.failed() {
            egui::Color32::LIGHT_RED
        } else {
            crate::skin::GOLD
        },
        cache.status(),
    );
    if cache.busy() {
        if let Some(p) = cache.progress() {
            crate::skin::loading_progress(ui, skin.as_ref(), p);
        } else {
            ui.spinner();
        }
        if button(ui, skin, "取消操作").clicked() {
            cache.cancel();
        }
    } else if cache.confirm_clear {
        ui.label("清除本机缓存并恢复原游戏目录？请确保原目录可用。");
        ui.horizontal_wrapped(|ui| {
            if button(ui, skin, "确认清除").clicked() {
                cache.clear();
            }
            if button(ui, skin, "保留缓存").clicked() {
                cache.confirm_clear = false;
            }
        });
    } else {
        if empty {
            ui.small("重新提取前，请在上方粘贴原游戏 Data 目录（含 MPQ 文件）。");
        } else {
            ui.small("从原游戏 Data 目录提取到本机缓存，重启后生效。不会修改原文件或内置素材。");
        }
        let mut extract = false;
        ui.horizontal_wrapped(|ui| {
            let label = if changed && !empty {
                "保存并提取"
            } else if cache.failed() {
                "重试提取"
            } else if cache.ready() || cache.mounted.is_some() {
                "重新提取"
            } else {
                "提取资源"
            };
            if button(ui, skin, label).clicked() {
                if empty {
                    source.request_focus();
                } else {
                    extract = true;
                }
            }
            if cache.ready() && !changed && button(ui, skin, "清除缓存").clicked() {
                cache.confirm_clear = true;
            }
        });
        if extract {
            if changed {
                state.draft.data_dir = state.draft.data_dir.trim().to_owned();
                if !std::path::Path::new(&state.draft.data_dir).is_dir() {
                    state.message = "找不到原游戏 Data 目录，请检查路径。".into();
                    source.request_focus();
                    return;
                }
                if let Err(error) = state.save_preferences() {
                    state.message = error;
                    return;
                }
                state.page = UiPage::Settings;
                state.open = true;
                state.cache.poll(&state.settings.data_dir);
            }
            state.message.clear();
            state.cache.start();
        }
    }
}

fn add_blank(draft: &mut crate::settings::Settings) {
    if let Ok(id) = draft.add_connection("新角色".into(), "https://localhost/status".into()) {
        let c = draft.connections.iter_mut().find(|c| c.id == id).unwrap();
        c.status_url.clear();
        draft.status_url.clear();
    }
}
fn binding_panel(
    ui: &mut egui::Ui,
    skin: &Option<crate::skin::WowSkin>,
    hall: &mut crate::guest::Hall,
    path: &std::path::Path,
    url: &str,
) {
    hall.poll(path, url);
    let busy = hall.busy();
    let b = hall.binding(path, url);
    let mut next = None;
    ui.separator();
    ui.label(egui::RichText::new(format!("账号归属    {}", b.label())).color(crate::skin::GOLD));
    ui.add_enabled_ui(!busy, |ui| match b.state.as_str() {
        "guest" => {
            ui.label("换机或移除连接前请先绑定账号，否则可能无法找回角色。");
            ui.horizontal(|ui| {
                if button(ui, skin, "绑定账号").clicked() {
                    next = Some(("claim", true))
                }
                if button(ui, skin, "获取认领码").clicked() {
                    next = Some(("claim", false))
                }
            });
        }
        "waiting" => {
            let remain = b.remaining();
            ui.label(format!(
                "在月影大厅登录并认领，再回到这里确认。剩余 {} 分 {:02} 秒",
                remain / 60,
                remain % 60
            ));
            ui.horizontal_wrapped(|ui| {
                if !b.code.is_empty() {
                    ui.label(
                        egui::RichText::new(&b.code)
                            .size(20.)
                            .color(crate::skin::GOLD),
                    );
                    if button(ui, skin, "复制认领码").clicked() {
                        ui.ctx().copy_text(b.code.clone())
                    }
                    if button(ui, skin, "前往绑定").clicked() {
                        let _ = crate::guest::browse(&format!("#claim={}", b.code));
                    }
                }
                if button(ui, skin, "重新生成").clicked() {
                    next = Some(("claim", false))
                }
                if button(ui, skin, "取消").clicked() {
                    next = Some(("cancel", false))
                }
            });
        }
        "pending" => {
            let check = b
                .request_id
                .get(..6)
                .unwrap_or_default()
                .to_ascii_uppercase();
            ui.label(format!(
                "申请账号  {}     核对码  {}     剩余 {} 秒",
                b.account,
                check,
                b.remaining()
            ));
            ui.colored_label(
                egui::Color32::LIGHT_RED,
                "请核对网页上的账号和核对码。绑定后不可重复认领。",
            );
            ui.horizontal(|ui| {
                if button(ui, skin, "确认绑定").clicked() {
                    next = Some(("confirm", false))
                }
                if button(ui, skin, "拒绝申请").clicked() {
                    next = Some(("cancel", false))
                }
            });
        }
        "bound" => {
            ui.label("角色已保存在月影大厅。你可以在其他设备登录后复制角色地址。");
        }
        _ => {
            ui.label("导入的地址仅供查看。认领需在创建角色的设备上操作。");
        }
    });
    if busy {
        ui.spinner();
    }
    if !hall.error.is_empty() && hall.error_url == url {
        ui.colored_label(egui::Color32::LIGHT_RED, &hall.error);
        if button(ui, skin, "刷新绑定进度").clicked() {
            next = Some(("status", false))
        }
    }
    if let Some((op, launch)) = next {
        hall.control(url, op, launch)
    }
}
