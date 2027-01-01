//! Real glyph shaping and Taffy layout; no GPU or proprietary font/skin fixture.
use super::*;
use bevy::{
    app::{HierarchyPropagatePlugin, PropagateSet},
    asset::{AssetPlugin, RenderAssetUsages},
    camera::{ComputedCameraValues, RenderTargetInfo},
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    text::{TextLayoutInfo, TextPlugin},
    ui::{
        ComputedUiRenderTargetInfo, ComputedUiTargetCamera, UiSystems, ui_layout_system,
        ui_surface::UiSurface, update::propagate_ui_target_cameras,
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
fn app() -> Result<App, Box<dyn std::error::Error>> {
    let mut owner = HostOwner::new(None)?;
    owner.open_graphics();
    let mut app = App::new();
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
    .insert_non_send(owner)
    .insert_resource(OptionsState {
        page: Page::Graphics,
        advanced: true,
        ..default()
    })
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
        Startup,
        (crate::bevy_shell::ui::setup, fixture, setup).chain(),
    )
    .add_systems(Update, super::super::projection::project)
    .add_systems(
        PostUpdate,
        propagate_ui_target_cameras.in_set(UiSystems::Prepare),
    )
    .add_systems(
        PostUpdate,
        (
            bevy::ui::widget::update_image_content_size_system,
            bevy::ui::widget::measure_text_system
                .after(bevy::text::detect_text_needs_rerender)
                .after(bevy::text::load_font_assets_into_font_collection),
        )
            .in_set(UiSystems::Content),
    )
    .add_systems(PostUpdate, ui_layout_system.in_set(UiSystems::Layout))
    .add_systems(
        PostUpdate,
        bevy::ui::widget::text_system.in_set(UiSystems::PostLayout),
    );
    app.world_mut().spawn((
        Window {
            resolution: (1024, 720).into(),
            ..default()
        },
        bevy::window::PrimaryWindow,
    ));
    app.update();
    for mut camera in app
        .world_mut()
        .query::<&mut Camera>()
        .iter_mut(app.world_mut())
    {
        camera.computed = ComputedCameraValues {
            target_info: Some(RenderTargetInfo {
                physical_size: UVec2::new(1024, 720),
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
fn row(app: &mut App, id: &str) -> Result<Entity, Box<dyn std::error::Error>> {
    app.world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, name)| (name.as_str() == id).then_some(entity))
        .ok_or_else(|| format!("missing {id}").into())
}
fn caption(app: &App, row: Entity) -> Result<Entity, Box<dyn std::error::Error>> {
    app.world()
        .get::<Children>(row)
        .ok_or("children")?
        .iter()
        .find(|entity| app.world().get::<Text>(*entity).is_some())
        .ok_or_else(|| "caption".into())
}
fn visible_glyph_right(layout: &TextLayoutInfo) -> f32 {
    // TextLayoutInfo.size uses Parley's full_width, including trailing spaces
    // beyond a soft break. Bound the actual rasterized glyphs instead.
    layout
        .glyphs
        .iter()
        .map(|glyph| glyph.position.x + glyph.atlas_info.rect.width() / 2.)
        .fold(0., f32::max)
}
#[test]
fn real_font_checkbox_labels_use_available_width_in_the_standard_options_dialog() -> TestResult {
    let mut app = app()?;
    for id in [
        "graphics.fullscreen",
        "graphics.vsync",
        "graphics.integer_scaling",
        "options.advanced",
    ] {
        let entity = row(&mut app, id)?;
        let text = caption(&app, entity)?;
        let shaped = app
            .world()
            .get::<TextLayoutInfo>(text)
            .ok_or("shaped caption")?;
        let row_size = app
            .world()
            .get::<ComputedNode>(entity)
            .ok_or("row geometry")?
            .size();
        let text_size = app
            .world()
            .get::<ComputedNode>(text)
            .ok_or("text geometry")?
            .size();
        assert!(
            !shaped.glyphs.is_empty(),
            "{id}: the fixture must shape real glyphs"
        );
        assert!(
            shaped.size.y <= 14.,
            "{id}: normal-width caption wraps: {:?}, text={text_size:?}, row={row_size:?}",
            shaped.size
        );
        assert_eq!(
            row_size.y,
            // V-Sync stands in one block with the frame limit.
            if id == "graphics.vsync" { 20. } else { 22. },
            "{id}: source row height differs: {row_size:?}"
        );
        assert!(
            visible_glyph_right(shaped) <= text_size.x + 1.,
            "{id}: glyphs overflow available text width"
        );
    }
    Ok(())
}
#[test]
fn real_font_checkbox_labels_still_wrap_when_the_available_row_is_genuinely_narrow() -> TestResult {
    let mut app = app()?;
    let entity = row(&mut app, "graphics.integer_scaling")?;
    let text = caption(&app, entity)?;
    app.world_mut().get_mut::<Node>(entity).ok_or("row")?.width = px(100.);
    for _ in 0..3 {
        app.update();
    }
    let shaped = app
        .world()
        .get::<TextLayoutInfo>(text)
        .ok_or("shaped caption")?;
    let row_size = app
        .world()
        .get::<ComputedNode>(entity)
        .ok_or("row geometry")?
        .size();
    let text_size = app
        .world()
        .get::<ComputedNode>(text)
        .ok_or("text geometry")?
        .size();
    assert!(!shaped.glyphs.is_empty());
    assert!(
        shaped.size.y > 22.,
        "narrow caption must retain multiline layout"
    );
    assert!(
        row_size.y >= shaped.size.y,
        "row must grow to contain wrapped text"
    );
    assert!(
        visible_glyph_right(shaped) <= text_size.x + 1.,
        "narrow text must not overflow horizontally: shaped={:?}, text={text_size:?}, row={row_size:?}",
        shaped.size
    );
    Ok(())
}

#[test]
fn graphics_control_help_opens_and_closes_without_editing_preferences() -> TestResult {
    let mut app = app()?;
    let before = app
        .world()
        .non_send::<HostOwner>()
        .preferences_draft()
        .ok_or("draft")?
        .clone();
    for id in [
        "graphics.fullscreen",
        "graphics.vsync",
        "graphics.integer_scaling",
        "graphics.world_zoom",
        "graphics.ambient",
        "graphics.indoor",
        "graphics.separator",
    ] {
        if id == "graphics.ambient" {
            // The light has its rows on the Effects page.
            let effects = row(&mut app, "options.page.Effects")?;
            app.world_mut()
                .trigger(bevy::ui_widgets::Activate { entity: effects });
            app.update();
        }
        let button = row(&mut app, &format!("{id}.help"))?;
        assert!(
            app.world().get::<TabIndex>(button).is_some(),
            "help must be keyboard reachable"
        );
        let detail = row(&mut app, &format!("{id}.help.text"))?;
        assert_eq!(
            app.world().get::<Node>(detail).ok_or("help node")?.display,
            Display::None
        );
        app.world_mut()
            .trigger(bevy::ui_widgets::Activate { entity: button });
        app.update();
        assert_eq!(
            app.world().get::<Node>(detail).ok_or("help node")?.display,
            Display::Flex
        );
        let text = app.world().get::<Text>(detail).ok_or("help text")?;
        assert!(
            text.0.len() > 60,
            "help must explain the control, not repeat its label"
        );
        let layout = app
            .world()
            .get::<TextLayoutInfo>(detail)
            .ok_or("help layout")?;
        let size = app
            .world()
            .get::<ComputedNode>(detail)
            .ok_or("help geometry")?
            .size();
        assert!(!layout.glyphs.is_empty());
        assert!(
            visible_glyph_right(layout) <= size.x + 1.,
            "help must wrap inside the page"
        );
        app.world_mut()
            .trigger(bevy::ui_widgets::Activate { entity: button });
        app.update();
        assert_eq!(
            app.world().get::<Node>(detail).ok_or("help node")?.display,
            Display::None
        );
    }
    assert_eq!(
        app.world().non_send::<HostOwner>().preferences_draft(),
        Some(&before)
    );
    Ok(())
}

#[test]
fn graphics_help_is_scoped_to_the_page_and_available_in_basic_options() -> TestResult {
    let mut app = app()?;
    let help = row(&mut app, "graphics.fullscreen.help")?;
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(help, bevy::input_focus::FocusCause::Navigated);
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity: help });
    let sound = row(&mut app, "options.page.Sound")?;
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity: sound });
    app.update();
    assert!(
        app.world().get_entity(help).is_err(),
        "old page help must be removed"
    );
    assert!(app.world().resource::<InputFocus>().get().is_none());
    let advanced = row(&mut app, "options.advanced")?;
    app.world_mut().trigger(bevy::ui_widgets::ValueChange {
        source: advanced,
        value: false,
        is_final: true,
    });
    app.update();
    // The compact page shares fullscreen and the two scales.
    for id in ["interface.scale.help", "graphics.world_zoom.help"] {
        row(&mut app, id)?;
    }
    let help = row(&mut app, "graphics.fullscreen.help")?;
    let detail = row(&mut app, "graphics.fullscreen.help.text")?;
    assert_eq!(
        app.world().get::<Node>(detail).ok_or("help node")?.display,
        Display::None
    );
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity: help });
    app.update();
    assert_eq!(
        app.world().get::<Node>(detail).ok_or("help node")?.display,
        Display::Flex
    );
    let cancel = row(&mut app, "options.cancel")?;
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity: cancel });
    app.update();
    let help = row(&mut app, "graphics.fullscreen.help")?;
    let detail = row(&mut app, "graphics.fullscreen.help.text")?;
    let display = app.world().get::<Node>(detail).ok_or("help node")?.display;
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity: help });
    app.update();
    assert_eq!(
        app.world().get::<Node>(detail).ok_or("help node")?.display,
        display,
        "closed options must reject stale help activation"
    );
    Ok(())
}

/// The line for the answer to an edit takes no place without a text and its own with one.
#[test]
fn the_feedback_line_has_the_height_of_its_text() -> TestResult {
    fn heights(app: &mut App, feedback: &str) -> Result<[f32; 2], Box<dyn std::error::Error>> {
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .feedback = feedback.into();
        for _ in 0..4 {
            app.update();
        }
        let world = app.world_mut();
        let line = world
            .query_filtered::<&ComputedNode, With<Feedback>>()
            .single(world)?
            .size()
            .y;
        let page = world
            .query_filtered::<&ComputedNode, With<PageBody>>()
            .single(world)?
            .size()
            .y;
        Ok([line, page])
    }
    let mut app = app()?;
    let [empty, whole_page] = heights(&mut app, "")?;
    assert!(empty.abs() < 0.01, "{empty}");
    let [line, page] = heights(&mut app, "Invalid preferences or conflicting key binding")?;
    // The small face has eight pixels.
    assert!(line >= 8., "{line}");
    assert!(
        (whole_page - page - line).abs() < 1.01,
        "{whole_page} {page} {line}"
    );
    assert!(heights(&mut app, "")?[0].abs() < 0.01);
    Ok(())
}

#[test]
fn a_category_has_its_original_icon_and_a_page_below_it_has_none() {
    use crate::bevy_shell::game_ui::art::own_icons::CENTRED;
    let first = Page::CATEGORIES.iter().filter_map(|pages| pages.first());
    for page in first.chain(&[Page::Basic, Page::Help]) {
        let key = icon_key(*page);
        assert!(
            CENTRED.iter().any(|(known, ..)| Some(*known) == key),
            "{page:?}"
        );
    }
    assert!(icon_key(Page::GeneralHotkeys).is_none());
    assert!(icon_key(Page::Shortcuts).is_none());
}
