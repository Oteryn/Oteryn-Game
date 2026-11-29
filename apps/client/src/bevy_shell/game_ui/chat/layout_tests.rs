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
            "/tests/assets/FiraMono-subset.ttf"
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
        (input.max.y - bounds.max.y).abs() < 0.5,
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
    // Aurelia's greeting from the live NPC dialogue catalogue.
    reply(
        Some((actor, npc_service::NpcConversationState::Open)),
        vec!["Welcome to my {shop}! Are you looking for a {trade}?".into()],
        1,
    );
    let mut owner = HostOwner::new(None)?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    app.insert_non_send(owner).init_resource::<ChatState>();
    app.add_systems(Update, project);
    app.update();
    {
        let play = app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?;
        let link = &play.link;
        link.chat_channel_dialog_open();
        link.chat_channel_dialog_select(link.chat_dialog_entries().len() - 1);
        assert!(link.chat_channel_dialog_confirm());
        assert_eq!(
            link.chat_panel().console.current,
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
    assert_eq!(color, Color::srgb_u8(0x1f, 0x9f, 0xfe));
    let row = world.get::<ChildOf>(parent).ok_or("keyword row")?.parent();
    assert_eq!(
        world
            .get::<EditableText>(row)
            .ok_or("selectable row")?
            .value(),
        "Welcome to my shop! Are you looking for a trade?"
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
                            label.is_some_and(|label| label.0 == "Welcome to my ")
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
