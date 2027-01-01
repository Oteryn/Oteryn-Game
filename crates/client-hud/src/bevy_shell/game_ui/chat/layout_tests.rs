//! The chat in a dock region of any shape, with real glyph shaping and Taffy layout.
use super::widgets::{self, TAB_HEIGHT};
use super::*;
use crate::bevy_shell::gameplay_dialogs::scale::{self, Module, ModuleScale};
use bevy::{
    app::{HierarchyPropagatePlugin, PropagateSet},
    asset::{AssetPlugin, RenderAssetUsages},
    camera::{ComputedCameraValues, RenderTargetInfo},
    ecs::system::RunSystemOnce,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    text::TextPlugin,
    ui::{
        ComputedUiRenderTargetInfo, ComputedUiTargetCamera, UiGlobalTransform, UiSystems,
        ui_layout_system, ui_surface::UiSurface, update::propagate_ui_target_cameras,
    },
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn fixture(
    mut skins: ResMut<Skins>,
    mut fonts: ResMut<Assets<Font>>,
    mut images: ResMut<Assets<Image>>,
) {
    skins.font = fonts.add(Font::from_bytes(
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../apps/client/tests/assets/FiraMono-subset.ttf"
        ))
        .to_vec(),
    ));
    let image = images.add(Image::new_fill(
        Extent3d {
            width: 32,
            height: 32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        &[53, 47, 41, 255],
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::all(),
    ));
    skins.frame = image.clone();
    skins.inset = image.clone();
    skins.buttons = source::ButtonImages {
        up: image.clone(),
        down: image,
    };
}

/// A window of 1280x720 whose chat dock region is `region` logical pixels, with fourteen open
/// tabs and the chat at `zoom`.
fn app(region: Vec2, zoom: f32) -> Result<App, Box<dyn std::error::Error>> {
    let mut app = App::new();
    let mut module_scale = ModuleScale::default();
    module_scale.set(Module::Chat, zoom);
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        TextPlugin,
        source::GlobalUiPlugin,
        HierarchyPropagatePlugin::<ComputedUiTargetCamera>::new(PostUpdate),
        HierarchyPropagatePlugin::<ComputedUiRenderTargetInfo>::new(PostUpdate),
    ))
    .init_asset::<Image>()
    .init_resource::<Assets<TextureAtlasLayout>>()
    .init_resource::<UiScale>()
    .init_resource::<UiSurface>()
    .init_resource::<InputFocus>()
    .insert_resource(module_scale)
    .configure_sets(
        PostUpdate,
        (
            UiSystems::Prepare,
            UiSystems::Propagate,
            UiSystems::Content,
            UiSystems::Layout,
            UiSystems::PostLayout,
        )
            .chain(),
    )
    .configure_sets(
        PostUpdate,
        PropagateSet::<ComputedUiTargetCamera>::default().in_set(UiSystems::Propagate),
    )
    .configure_sets(
        PostUpdate,
        PropagateSet::<ComputedUiRenderTargetInfo>::default().in_set(UiSystems::Propagate),
    )
    .add_systems(
        PostUpdate,
        (
            scale::apply.before(UiSystems::Prepare),
            propagate_ui_target_cameras.in_set(UiSystems::Prepare),
            bevy::ui::widget::measure_text_system
                .after(bevy::text::detect_text_needs_rerender)
                .after(bevy::text::load_font_assets_into_font_collection)
                .in_set(UiSystems::Content),
            ui_layout_system.in_set(UiSystems::Layout),
            bevy::ui::widget::text_system.in_set(UiSystems::PostLayout),
        ),
    );
    app.world_mut().spawn((
        Window {
            resolution: (1280, 720).into(),
            ..default()
        },
        bevy::window::PrimaryWindow,
    ));
    app.world_mut()
        .run_system_once(crate::bevy_shell::ui::setup)
        .map_err(|error| format!("{error:?}"))?;
    app.world_mut()
        .run_system_once(fixture)
        .map_err(|error| format!("{error:?}"))?;
    let chat = app
        .world_mut()
        .spawn(Node {
            position_type: PositionType::Absolute,
            left: px(10.),
            top: px(10.),
            width: px(region.x),
            height: px(region.y),
            ..default()
        })
        .id();
    let other = app.world_mut().spawn(Node::default()).id();
    app.insert_resource(GameRegions {
        vitals: other,
        minimap: other,
        equipment: other,
        containers: other,
        battle: other,
        skills: other,
        vip: other,
        analyzers: other,
        chat,
        bars: other,
        world: other,
    });
    app.world_mut()
        .run_system_once(widgets::setup)
        .map_err(|error| format!("{error:?}"))?;
    let tabs = app
        .world_mut()
        .query_filtered::<Entity, With<Tabs>>()
        .single(app.world())?;
    for _ in 0..14 {
        let tab = app
            .world_mut()
            .spawn(widgets::fixed(Vec2::new(96., TAB_HEIGHT)))
            .id();
        app.world_mut().entity_mut(tabs).add_child(tab);
    }
    app.update();
    for mut camera in app
        .world_mut()
        .query::<&mut Camera>()
        .iter_mut(app.world_mut())
    {
        camera.computed = ComputedCameraValues {
            target_info: Some(RenderTargetInfo {
                physical_size: UVec2::new(1280, 720),
                scale_factor: 1.,
            }),
            ..default()
        };
    }
    for _ in 0..4 {
        app.update();
    }
    Ok(app)
}

/// The logical rectangle of `entity`.
fn rect(app: &App, entity: Entity) -> Result<Rect, Box<dyn std::error::Error>> {
    let node = app.world().get::<ComputedNode>(entity).ok_or("geometry")?;
    let transform = app
        .world()
        .get::<UiGlobalTransform>(entity)
        .ok_or("transform")?;
    Ok(Rect::from_center_size(
        transform.translation,
        node.size() * node.inverse_scale_factor,
    ))
}
fn single<F: bevy::ecs::query::QueryFilter>(
    app: &mut App,
) -> Result<Entity, Box<dyn std::error::Error>> {
    Ok(app
        .world_mut()
        .query_filtered::<Entity, F>()
        .single(app.world())?)
}

fn assert_docked(region: Vec2, zoom: f32) -> TestResult {
    let mut app = app(region, zoom)?;
    let chat = app.world().resource::<GameRegions>().chat;
    let bounds = rect(&app, chat)?;
    assert_eq!(bounds.size(), region);
    let row = single::<With<ComposeRow>>(&mut app)?;
    let input = rect(&app, row)?;
    // The input row sits at the bottom of the region, at its scaled height.
    assert!(
        (input.max.y + 3. - bounds.max.y).abs() < 0.5,
        "{input:?} in {bounds:?}"
    );
    assert_eq!(input.height(), 16. * zoom);
    let mode = single::<With<ChatModeButton>>(&mut app)?;
    let mode = rect(&app, mode)?;
    assert!(mode.max.x <= bounds.max.x + 0.5, "{mode:?} in {bounds:?}");
    assert!(mode.min.x >= bounds.min.x - 0.5, "{mode:?} in {bounds:?}");
    // The fourteen tabs overflow the strip, which scrolls instead of widening the module.
    let tabs = single::<With<Tabs>>(&mut app)?;
    let strip = rect(&app, tabs)?;
    assert!(strip.max.x <= bounds.max.x + 0.5, "{strip:?} in {bounds:?}");
    assert_eq!(strip.height(), TAB_HEIGHT * zoom);
    let content = app
        .world()
        .get::<ComputedNode>(tabs)
        .ok_or("tabs")?
        .content_size;
    assert!(content.x > strip.width(), "{content:?} {strip:?}");
    // The transcript keeps the space between the tab strip and the input row.
    let history = single::<With<HistoryScroll>>(&mut app)?;
    let history = rect(&app, history)?;
    assert!(history.min.y >= strip.max.y - 0.5 && history.max.y <= input.min.y + 0.5);
    assert!(history.width() <= bounds.width() + 0.5);
    Ok(())
}

#[test]
fn chat_tabs_stand_side_by_side() -> TestResult {
    let mut app = app(Vec2::new(700., 300.), 1.)?;
    let strip = single::<With<Tabs>>(&mut app)?;
    let tabs = app.world().get::<Children>(strip).ok_or("tabs")?;
    let first = rect(&app, tabs[0])?;
    let second = rect(&app, tabs[1])?;
    assert_eq!(second.min.x - first.max.x, 0.);
    Ok(())
}

#[test]
fn chat_fits_offline_preview_dock() -> TestResult {
    assert_docked(Vec2::new(640., 176.), 1.)
}

#[test]
fn narrow_chat_keeps_hint_inside_input_at_minimum_zoom() -> TestResult {
    let mut app = app(Vec2::new(180., 150.), ModuleScale::MIN)?;
    let hint = single::<With<widgets::Placeholder>>(&mut app)?;
    let frame = single::<With<widgets::InputArea>>(&mut app)?;
    let hint = rect(&app, hint)?;
    let frame = rect(&app, frame)?;
    assert!(hint.min.x >= frame.min.x && hint.max.x <= frame.max.x);
    Ok(())
}

#[test]
fn chat_fits_a_tall_side_column_dock() -> TestResult {
    assert_docked(Vec2::new(300., 700.), 1.)
}

#[test]
fn chat_fits_a_wide_shallow_bottom_dock() -> TestResult {
    assert_docked(Vec2::new(1200., 150.), 1.)
}

#[test]
fn chat_at_150_percent_scales_tabs_input_and_fonts() -> TestResult {
    assert_docked(Vec2::new(300., 700.), 1.5)?;
    let mut app = app(Vec2::new(300., 700.), 1.5)?;
    let tabs = single::<With<Tabs>>(&mut app)?;
    let first = app
        .world()
        .get::<Children>(tabs)
        .and_then(|children| children.first().copied())
        .ok_or("tab")?;
    assert_eq!(rect(&app, first)?.width(), 144.);
    let mut fonts = app
        .world_mut()
        .query::<(&scale::ScaledFont, &bevy::text::TextFont)>();
    let mut checked = 0;
    for (scaled, font) in fonts.iter(app.world()) {
        assert_eq!(font.font_size, bevy::text::FontSize::Px(scaled.size * 1.5));
        checked += 1;
    }
    assert!(checked > 0);
    Ok(())
}

#[test]
fn npc_tab_styles_and_sends_only_live_keyword_spans() -> TestResult {
    use crate::combat_input::PlayCommand;
    use bevy::{
        picking::{
            backend::HitData,
            events::{Pointer, PointerClick},
            pointer::{Location, PointerButton, PointerId},
        },
        text::{ComputedTextBlock, TextLayoutInfo},
    };
    use oteryn_session::{AppliedDelta, EntityRef, SessionEvent, npc_service};

    let mut app = app(Vec2::new(360., 200.), 1.)?;
    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.bevy_npc_dialogue_supported();
    let actor = EntityRef {
        identity: [9; 16],
        generation: 2,
    };
    let reply = |open, lines, revision| {
        outbox.push(vec![SessionEvent::NpcConversation(AppliedDelta {
            server_sequence: revision,
            base_revision: revision - 1,
            new_revision: revision,
            value: npc_service::NpcConversation { open, lines },
        })]);
    };
    let mut owner = HostOwner::new(None)?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    app.insert_non_send(owner).init_resource::<ChatState>();
    app.add_systems(Update, project);
    app.update();
    // Aurelia's greeting from the live NPC dialogue catalogue.
    reply(
        Some((actor, npc_service::NpcConversationState::Open)),
        vec!["Welcome to my {shop}! Are you looking for a {trade}?".into()],
        1,
    );
    app.update();
    {
        let play = app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?;
        // The greeting opened and selected the tab.
        assert_eq!(
            play.link.chat_panel().console.current,
            Some(oteryn_client_ui::chat::ChannelTab::Npc)
        );
    }
    app.update();
    app.update();

    let world = app.world_mut();
    let (span, parent, color) = world
        .query::<(Entity, &TextSpan, &ChildOf, &TextColor)>()
        .iter(world)
        .find_map(|(entity, text, parent, color)| {
            (text.0 == "trade").then_some((entity, parent.parent(), color.0))
        })
        .ok_or("inline trade keyword missing from rendered NPC reply")?;
    assert_eq!(color, Color::srgb_u8(32, 160, 255));
    let row = world.get::<ChildOf>(parent).ok_or("keyword row")?.parent();
    assert_eq!(
        world
            .get::<EditableText>(row)
            .ok_or("selectable row")?
            .value()
            .to_string()
            // The time comes first.
            .split_once(' ')
            .map(|(_, line)| line.to_owned())
            .as_deref(),
        Some("Welcome to my shop! Are you looking for a trade?")
    );
    let block = world.get::<ComputedTextBlock>(parent).ok_or("text block")?;
    let layout = world.get::<TextLayoutInfo>(parent).ok_or("text layout")?;
    let node = world.get::<ComputedNode>(parent).ok_or("text node")?;
    let transform = world
        .get::<UiGlobalTransform>(parent)
        .ok_or("text transform")?;
    let position = |is_keyword| -> Result<Vec2, Box<dyn std::error::Error>> {
        let run = layout
            .run_geometry
            .iter()
            .find(|run| {
                block
                    .entities()
                    .get(run.section_index as usize)
                    .is_some_and(|section| {
                        let label = world.get::<TextSpan>(section.entity);
                        if is_keyword {
                            section.entity == span
                        } else {
                            label.is_some_and(|label| label.0.ends_with("Welcome to my "))
                        }
                    })
            })
            .ok_or("text run missing from layout")?;
        Ok(transform.transform_point2(node.content_box().min + run.bounds.center()))
    };
    let prose = position(false)?;
    let keyword = position(true)?;
    let click = |app: &mut App, position| {
        app.world_mut().trigger(PointerClick {
            entity: row,
            pointer: Pointer::new(
                PointerId::Mouse,
                Location {
                    target: bevy::camera::NormalizedRenderTarget::None {
                        width: 1280,
                        height: 720,
                    },
                    position,
                },
            ),
            button: PointerButton::Primary,
            hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
            duration: std::time::Duration::ZERO,
            count: 1,
        });
    };
    let play = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?;
    assert_eq!(
        oteryn_client_ui::chat::panel_text(&play.link.chat_panel()),
        "Welcome to my shop! Are you looking for a trade?\n"
    );
    click(&mut app, prose);
    assert!(commands.try_recv().is_err());
    click(&mut app, keyword);
    let PlayCommand::NpcTalk(intent) = commands.try_recv()? else {
        return Err("click did not send NPC talk".into());
    };
    assert_eq!(intent.npc_actor, actor);
    assert_eq!(intent.text, "trade");

    reply(None, Vec::new(), 2);
    click(&mut app, keyword);
    assert!(commands.try_recv().is_err());
    app.update();
    assert!(app.world().get::<TextSpan>(span).is_some());
    Ok(())
}

fn unread_chat(
    target_selected: bool,
) -> Result<(App, crate::play::Outbox), Box<dyn std::error::Error>> {
    let mut app = app(Vec2::new(250., 200.), 1.)?;
    let (link, _commands, outbox) = crate::play::play_channel();
    let mut owner = HostOwner::new(None)?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    app.insert_non_send(owner)
        .init_resource::<ChatState>()
        .add_systems(Update, (project, second_tab::update).chain())
        .add_systems(Last, widgets::overflow_colors);
    app.update();
    let link = chat_link(&app)?;
    assert!(link.chat_open_conversation("Aurelia"));
    assert!(link.chat_open_conversation("Cipfried"));
    if !target_selected {
        link.chat_console_tab(ConsoleTab::All);
    }
    app.update();
    let strip = single::<With<Tabs>>(&mut app)?;
    let hidden = *app
        .world()
        .get::<Children>(strip)
        .and_then(|tabs| tabs.last())
        .ok_or("Cipfried tab")?;
    assert!(rect(&app, hidden)?.min.x >= rect(&app, strip)?.max.x);
    Ok((app, outbox))
}

fn chat_link(app: &App) -> Result<&crate::play::PlayLink, Box<dyn std::error::Error>> {
    Ok(&app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link)
}

fn receive_from_cipfried(outbox: &crate::play::Outbox) {
    use oteryn_session::{AppliedDelta, ChatLine, SessionEvent};

    outbox.push(vec![SessionEvent::ChatLine(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: ChatLine::Private {
            speaker_name: "Cipfried".into(),
            text: "How are you?".into(),
        },
    })]);
}

fn arrow_colors(app: &mut App) -> Result<[Color; 2], Box<dyn std::error::Error>> {
    let row = single::<With<TabRow>>(app)?;
    let children = app.world().get::<Children>(row).ok_or("tab row")?;
    let caption_color = |arrow| {
        let caption = app.world().get::<Children>(arrow)?.first()?;
        app.world().get::<TextColor>(*caption).map(|color| color.0)
    };
    Ok([
        caption_color(children[0]).ok_or("previous arrow caption")?,
        caption_color(children[2]).ok_or("next arrow caption")?,
    ])
}

#[test]
fn tab_row_follows_the_reference_button_order_and_split_mirrors_the_tab() -> TestResult {
    let (mut app, _outbox) = unread_chat(true)?;
    let row = single::<With<TabRow>>(&mut app)?;
    let tabs = single::<With<Tabs>>(&mut app)?;
    let order: Vec<String> = app
        .world()
        .get::<Children>(row)
        .ok_or("tab row")?
        .iter()
        .map(|child| {
            if child == tabs {
                return "tabs".to_owned();
            }
            if let Some(name) = app.world().get::<Name>(child) {
                return name.as_str().to_owned();
            }
            app.world()
                .get::<Children>(child)
                .and_then(|caption| caption.first())
                .and_then(|caption| app.world().get::<Text>(*caption))
                .map(|text| text.0.clone())
                .unwrap_or_default()
        })
        .collect();
    assert_eq!(
        order,
        [
            "<",
            "tabs",
            ">",
            "x",
            "chat.server-messages",
            "+",
            "chat.ignore-list",
            "chat.exiva",
            "chat.split",
        ]
    );
    // The buttons keep clear of the chat float button at the right end.
    let split = *app
        .world()
        .get::<Children>(row)
        .and_then(|children| children.last())
        .ok_or("split button")?;
    assert!(rect(&app, split)?.max.x <= rect(&app, row)?.max.x - 15.5);
    chat_link(&app)?.open_chat();
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity: split });
    assert!(chat_link(&app)?.chat_panel().console.mirror.is_some());
    // The empty tab is now the lit tab of the second channel.
    let caption = |app: &App| {
        let children = app.world().get::<Children>(split)?;
        let text = children
            .iter()
            .find_map(|child| app.world().get::<Text>(child))?;
        Some((
            text.0.clone(),
            app.world().get::<bevy::ui::Checked>(split).is_some(),
        ))
    };
    assert_eq!(caption(&app), Some((String::new(), false)));
    app.update();
    assert_eq!(caption(&app), Some(("Local Chat".into(), true)));
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity: split });
    app.update();
    assert_eq!(caption(&app), Some((String::new(), false)));
    Ok(())
}

#[test]
fn unread_message_in_hidden_right_chat_marks_only_next_arrow() -> TestResult {
    let (mut app, outbox) = unread_chat(false)?;
    receive_from_cipfried(&outbox);
    app.update();
    assert_eq!(
        arrow_colors(&mut app)?,
        [source::TEXT_COLOR, Color::srgb_u8(255, 70, 70)]
    );
    Ok(())
}

#[test]
fn unread_message_in_partially_clipped_right_chat_marks_only_next_arrow() -> TestResult {
    let (mut app, outbox) = unread_chat(false)?;
    let strip = single::<With<Tabs>>(&mut app)?;
    let tab = *app
        .world()
        .get::<Children>(strip)
        .and_then(|tabs| tabs.last())
        .ok_or("Cipfried tab")?;
    let right = rect(&app, strip)?.max.x;
    let scroll = rect(&app, tab)?.min.x - right + 1.;
    app.world_mut()
        .get_mut::<ScrollPosition>(strip)
        .ok_or("tab scroll position")?
        .x = scroll;
    receive_from_cipfried(&outbox);
    app.update();

    let bounds = rect(&app, tab)?;
    assert!(bounds.min.x < right && right < bounds.max.x);
    assert_eq!(
        arrow_colors(&mut app)?,
        [source::TEXT_COLOR, Color::srgb_u8(255, 70, 70)]
    );
    Ok(())
}

#[test]
fn unread_chat_selection_clears_overflow_arrow() -> TestResult {
    let (mut app, outbox) = unread_chat(false)?;
    receive_from_cipfried(&outbox);
    app.update();
    assert_eq!(arrow_colors(&mut app)?[1], Color::srgb_u8(255, 70, 70));
    let target = oteryn_client_ui::chat::ChannelTab::Conversation("Cipfried".into());
    commands::select(chat_link(&app)?, &commands::Tab::Channel(target.clone()));
    assert_eq!(chat_link(&app)?.chat_panel().console.current, Some(target));
    app.update();
    assert_eq!(arrow_colors(&mut app)?, [source::TEXT_COLOR; 2]);
    chat_link(&app)?.chat_console_tab(ConsoleTab::All);
    app.update();
    assert_eq!(arrow_colors(&mut app)?, [source::TEXT_COLOR; 2]);
    Ok(())
}

#[test]
fn message_in_selected_hidden_chat_marks_no_overflow_arrow() -> TestResult {
    let (mut app, outbox) = unread_chat(true)?;
    receive_from_cipfried(&outbox);
    app.update();
    assert_eq!(arrow_colors(&mut app)?, [source::TEXT_COLOR; 2]);
    chat_link(&app)?.chat_console_tab(ConsoleTab::All);
    app.update();
    assert_eq!(arrow_colors(&mut app)?, [source::TEXT_COLOR; 2]);
    Ok(())
}

fn receive_local_message(outbox: &crate::play::Outbox) {
    use oteryn_session::{
        ActorPosition, AppliedDelta, ChatLine, ChatSpeaker, ChatSpeechMode, SessionEvent,
    };

    outbox.push(vec![SessionEvent::ChatLine(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: ChatLine::Local {
            speaker: ChatSpeaker {
                identity: [1; 16],
                generation: std::num::NonZeroU64::MIN,
            },
            position: ActorPosition {
                x: 100,
                y: 100,
                floor: 7,
            },
            speaker_name: "Aurelia".into(),
            mode: ChatSpeechMode::Say,
            text: "Welcome!".into(),
        },
    })]);
}

#[test]
fn unread_message_in_hidden_left_chat_marks_only_previous_arrow() -> TestResult {
    let (mut app, outbox) = unread_chat(true)?;
    let strip = single::<With<Tabs>>(&mut app)?;
    app.world_mut()
        .get_mut::<ScrollPosition>(strip)
        .ok_or("tab scroll position")?
        .x = 1_000.;
    app.update();
    let local = app.world().get::<Children>(strip).ok_or("tabs")?[0];
    assert!(rect(&app, local)?.max.x <= rect(&app, strip)?.min.x);

    receive_local_message(&outbox);
    app.update();
    assert_eq!(
        arrow_colors(&mut app)?,
        [Color::srgb_u8(255, 70, 70), source::TEXT_COLOR]
    );
    Ok(())
}

#[test]
fn unread_message_in_partially_clipped_left_chat_marks_only_previous_arrow() -> TestResult {
    let (mut app, outbox) = unread_chat(true)?;
    let strip = single::<With<Tabs>>(&mut app)?;
    let tab = app.world().get::<Children>(strip).ok_or("tabs")?[0];
    let left = rect(&app, strip)?.min.x;
    let scroll = rect(&app, tab)?.max.x - left - 1.;
    app.world_mut()
        .get_mut::<ScrollPosition>(strip)
        .ok_or("tab scroll position")?
        .x = scroll;
    receive_local_message(&outbox);
    app.update();

    let bounds = rect(&app, tab)?;
    assert!(bounds.min.x < left && left < bounds.max.x);
    assert_eq!(
        arrow_colors(&mut app)?,
        [Color::srgb_u8(255, 70, 70), source::TEXT_COLOR]
    );
    Ok(())
}

#[test]
fn first_pm_marks_the_auto_opened_hidden_tab_and_leaves_local_read() -> TestResult {
    use oteryn_client_ui::chat::ChannelTab;

    let (mut app, outbox) = unread_chat(true)?;
    let target = ChannelTab::Conversation("Alice".into());
    assert!(
        !chat_link(&app)?
            .chat_panel()
            .console
            .channels
            .contains(&target)
    );
    outbox.bevy_publish_conversation(oteryn_session::ChatLine::Private {
        speaker_name: "Alice".into(),
        text: "Hello from Thais.".into(),
    });
    app.update();
    let panel = chat_link(&app)?.chat_panel();
    assert_eq!(panel.console.channels.last(), Some(&target));
    let strip = single::<With<Tabs>>(&mut app)?;
    let tab = *app
        .world()
        .get::<Children>(strip)
        .and_then(|tabs| tabs.last())
        .ok_or("Alice tab")?;
    assert!(rect(&app, tab)?.min.x >= rect(&app, strip)?.max.x);
    assert_eq!(
        arrow_colors(&mut app)?,
        [source::TEXT_COLOR, Color::srgb_u8(255, 70, 70)]
    );
    assert!(panel.console.tab_unread(Some(&target)));
    assert!(!panel.console.tab_unread(None));
    Ok(())
}

#[test]
fn visible_server_notices_mark_the_hidden_server_log_unread() -> TestResult {
    use oteryn_client_ui::chat::ChannelTab;
    use oteryn_session::{AppliedDelta, ServerMessage, SessionEvent};

    let (mut app, outbox) = unread_chat(false)?;
    let chat = app.world().resource::<GameRegions>().chat;
    app.world_mut()
        .get_mut::<Node>(chat)
        .ok_or("chat region")?
        .width = px(222.);
    app.update();
    let strip = single::<With<Tabs>>(&mut app)?;
    let server_log = app.world().get::<Children>(strip).ok_or("tabs")?[1];
    assert!(matches!(
        app.world()
            .get::<Control>(server_log)
            .ok_or("server log button")?
            .action,
        Action::Tab(commands::Tab::Channel(ChannelTab::ServerLog))
    ));
    assert!(rect(&app, server_log)?.min.x >= rect(&app, strip)?.max.x);

    let receive = |revision, value| {
        outbox.push(vec![SessionEvent::ServerMessage(AppliedDelta {
            server_sequence: revision,
            base_revision: revision - 1,
            new_revision: revision,
            value,
        })]);
    };
    crate::play::feature_0007_chat::protocol::edit_chat_fixture(chat_link(&app)?, |panel| {
        panel.console.filters.status = false;
    });
    receive(1, ServerMessage::StatusText("You are exhausted.".into()));
    app.update();
    assert_eq!(arrow_colors(&mut app)?, [source::TEXT_COLOR; 2]);
    receive(2, ServerMessage::Advance("You advanced to level 8.".into()));
    app.update();
    assert_eq!(
        arrow_colors(&mut app)?,
        [source::TEXT_COLOR, Color::srgb_u8(255, 70, 70)]
    );
    let target = commands::Tab::Channel(ChannelTab::ServerLog);
    commands::select(chat_link(&app)?, &target);
    app.update();
    assert_eq!(arrow_colors(&mut app)?, [source::TEXT_COLOR; 2]);
    Ok(())
}

#[test]
fn npc_reply_selects_the_npc_tab() -> TestResult {
    use oteryn_client_ui::chat::ChannelTab;
    use oteryn_session::{AppliedDelta, EntityRef, SessionEvent, npc_service};

    let (mut app, outbox) = unread_chat(false)?;
    outbox.bevy_npc_dialogue_supported();
    let reply = |revision, lines| {
        outbox.push(vec![SessionEvent::NpcConversation(AppliedDelta {
            server_sequence: revision,
            base_revision: revision - 1,
            new_revision: revision,
            value: npc_service::NpcConversation {
                open: Some((
                    EntityRef {
                        identity: [9; 16],
                        generation: 2,
                    },
                    npc_service::NpcConversationState::Open,
                )),
                lines,
            },
        })]);
    };
    let greeting = "Welcome to my shop!".to_owned();
    reply(1, vec![greeting.clone()]);
    let link = chat_link(&app)?;
    link.chat_open_entry(&ChannelEntry::Local(ChannelTab::Npc));
    assert_eq!(link.chat_panel().console.current, Some(ChannelTab::Npc));
    link.chat_console_tab(ConsoleTab::All);
    app.update();
    let strip = single::<With<Tabs>>(&mut app)?;
    let tab = *app
        .world()
        .get::<Children>(strip)
        .and_then(|tabs| tabs.last())
        .ok_or("NPC tab")?;
    assert!(rect(&app, tab)?.min.x >= rect(&app, strip)?.max.x);
    // The same words again are no new line; new words select the tab.
    reply(2, vec![greeting.clone()]);
    app.update();
    assert_eq!(chat_link(&app)?.chat_panel().console.current, None);
    reply(3, vec![greeting, "Would you like to trade?".into()]);
    app.update();
    assert_eq!(
        chat_link(&app)?.chat_panel().console.current,
        Some(ChannelTab::Npc)
    );
    Ok(())
}

#[test]
fn short_channel_tabs_give_up_padding_before_clipping_local_chat() -> TestResult {
    for zoom in [0.75, 1., 1.5, 2.] {
        let mut app = app(Vec2::new(572. * zoom, 190. * zoom), zoom)?;
        let strip = single::<With<Tabs>>(&mut app)?;
        app.world_mut().entity_mut(strip).despawn_children();
        let mut ids = Vec::new();
        for label in ["Local Chat", "Loot", "Server Log", "NPC"] {
            let id = app.world_mut().spawn(widgets::tab_layout(label)).id();
            app.world_mut().entity_mut(strip).add_child(id);
            ids.push(id);
        }
        app.update();
        app.update();
        let area = rect(&app, strip)?;
        assert!(rect(&app, ids[0])?.min.x >= area.min.x - 1.);
        assert!(rect(&app, ids[3])?.max.x <= area.max.x + 1.);
        for (id, minimum) in ids.into_iter().zip([94., 56., 94., 56.]) {
            assert!(rect(&app, id)?.width() >= minimum * zoom - 1.);
        }
    }
    Ok(())
}

#[test]
fn plain_chat_message_reflows_when_split_narrows_history() -> TestResult {
    let mut app = app(Vec2::new(500., 220.), 1.)?;
    let message = single::<With<Transcript>>(&mut app)?;
    let history = single::<With<HistoryScroll>>(&mut app)?;
    let measure = app.world().get::<Children>(message).ok_or("measurement")?[0];
    let value = "Choose a valid player name and try again with a different name";
    app.world_mut().get_mut::<Text>(measure).ok_or("text")?.0 = value.into();
    let mut editor = EditableText::new(value);
    editor.visible_lines = None;
    app.world_mut().entity_mut(message).insert(editor);
    for _ in 0..3 {
        app.update();
    }
    let before = rect(&app, message)?;
    app.world_mut()
        .get_mut::<Node>(history)
        .ok_or("history")?
        .width = percent(50.);
    for _ in 0..3 {
        app.update();
    }
    let after = rect(&app, message)?;
    assert!(after.width() < before.width());
    assert!(after.height() > before.height(), "{before:?} -> {after:?}");
    Ok(())
}
