//! The frame of the window: its place in the corner of the map, the NPC on its podium with the
//! name beside it, and the two buttons of the title line.
use super::{super::outfit::preview::Assets as Artwork, *};
use crate::bevy_shell::{
    game_ui::{
        parts::{HoverText, LocalPicture, local_over},
        viewport::WorldViewport,
    },
    gameplay_dialogs::popup::context_caption,
    ui::window_layout::WindowLayouts,
};
use bevy::{ui::InteractionDisabled, window::PrimaryWindow};
use bevy_tasks::{IoTaskPool, Task, futures::check_ready};
use oteryn_client_ui::inspection::OutfitPortrait;
use oteryn_session::EntityRef;

/// The width of the trade column at 100%, and of the line and the gaps before it.
pub(super) const TRADE: f32 = 177.;
const BEFORE_TRADE: f32 = 23.;
/// The podium and the ribbon stand this far over the upper edge.
const OVER_THE_EDGE: f32 = 8.;
const PODIUM: LocalPicture = LocalPicture::whole("images/backdrop-npcdialog-podestal.png", 65, 67);
const RIBBON: LocalPicture = LocalPicture {
    cell: Some([16, 0, 170, 27]),
    ..LocalPicture::whole("images/blue-golden-flag-banner.png", 186, 27)
};
const SIDE: u32 = 96;

#[derive(Clone, Copy)]
pub(super) struct Widgets {
    portrait: Entity,
    name: Entity,
    options: Entity,
}

/// Stands in an empty text field.
#[derive(Component)]
pub(super) struct Hint(Entity);

type Drawn = (Option<Artwork>, Option<Vec<u8>>);

/// The NPC on the podium; its pixels are drawn away from the game schedule.
#[derive(Resource, Default)]
pub(super) struct Portrait {
    npc: Option<EntityRef>,
    artwork: Option<Artwork>,
    task: Option<Task<Drawn>>,
    shown: Option<(Entity, OutfitPortrait)>,
}

pub(super) fn build(
    commands: &mut Commands,
    skin: &Skins,
    panel: Entity,
    generation: u64,
    options_selected: bool,
) -> Widgets {
    let place = |left: f32, top: f32, size: Vec2| Node {
        position_type: PositionType::Absolute,
        left: px(left),
        top: px(top),
        width: px(size.x),
        height: px(size.y),
        ..default()
    };
    let mut part = |name: &'static str, node: Node| {
        commands
            .spawn((
                Name::new(name),
                node,
                ZIndex(1),
                Pickable::IGNORE,
                ChildOf(panel),
            ))
            .id()
    };
    let ribbon = part("npc-shop.ribbon", place(0., -7., Vec2::new(170., 27.)));
    let podium = part("npc-shop.podium", place(13., -6., Vec2::new(65., 67.)));
    let title = part(
        "npc-shop.title",
        Node {
            right: px(40.),
            width: Val::Auto,
            align_items: AlignItems::Center,
            overflow: Overflow::clip(),
            ..place(84., -7., Vec2::new(0., 27.))
        },
    );
    let bar = commands
        .spawn((
            place(0., 7., Vec2::new(170., 17.)),
            BackgroundColor(Color::srgb_u8(24, 40, 88)),
            Pickable::IGNORE,
            ChildOf(ribbon),
        ))
        .id();
    local_over(commands, ribbon, bar, RIBBON, 170., Color::WHITE);
    // Without the picture the NPC stands on the frame itself.
    let ground = commands
        .spawn((Node::default(), Pickable::IGNORE, ChildOf(podium)))
        .id();
    local_over(commands, podium, ground, PODIUM, 67., Color::WHITE);
    // The feet of the outfit are in the lower right quarter of its picture.
    let portrait = commands
        .spawn((
            Name::new("npc-shop.portrait"),
            ImageNode {
                color: Color::NONE,
                ..default()
            },
            place(-40., -38., Vec2::splat(SIDE as f32)),
            Pickable::IGNORE,
            ChildOf(podium),
        ))
        .id();
    let name = commands
        .spawn((
            source::text("", source::font(skin.font.clone(), false)),
            ChildOf(title),
        ))
        .try_insert((
            Name::new("npc-shop.name"),
            TextColor(Color::srgb_u8(192, 192, 192)),
        ))
        .id();
    let mut button = |kind, caption, name, right| {
        let button = widgets::action(commands, skin, panel, generation, kind, caption, 12.);
        commands
            .entity(button)
            .try_insert((Name::new(name), ZIndex(1)))
            .entry::<Node>()
            .and_modify(move |mut node| {
                node.position_type = PositionType::Absolute;
                node.right = px(right);
                node.top = px(3.);
                node.height = px(12.);
            });
        button
    };
    button(Kind::Close, "x", "npc-shop.close", 4.);
    let options = button(Kind::Options, "=", "npc-shop.options", 18.);
    let mut words = context_caption("Options", "Opcje").to_owned();
    if !options_selected {
        words.push('\n');
        words.push_str(context_caption(
            "Buy in backpacks: unavailable from this server. Purchases use your existing backpack.",
            "Kupowanie w plecakach jest tu niedostępne. Zakupy trafią do Twojego plecaka.",
        ));
    }
    commands
        .entity(options)
        .try_insert(HoverText(words))
        .observe(menu::options);
    Widgets {
        portrait,
        name,
        options,
    }
}

/// Shows `words` in the frame of `editor` while nothing is typed.
pub(super) fn hint(
    commands: &mut Commands,
    skin: &Skins,
    frame: Entity,
    editor: Entity,
    words: &str,
) {
    commands
        .spawn((
            source::text(words, source::font(skin.font.clone(), false)),
            ChildOf(frame),
        ))
        .try_insert((
            Hint(editor),
            TextColor(Color::srgb_u8(112, 112, 112)),
            Node {
                position_type: PositionType::Absolute,
                left: px(4.),
                top: px(1.),
                ..default()
            },
        ));
}

pub(super) fn hints(
    mut hints: Query<(&Hint, &mut Node)>,
    editors: Query<(&EditableText, Has<InteractionDisabled>)>,
) {
    for (Hint(editor), mut node) in &mut hints {
        let shows = editors
            .get(*editor)
            .is_ok_and(|(text, disabled)| !disabled && text.value().to_string().is_empty());
        show(&mut node, shows);
    }
}

pub(super) fn show(node: &mut Mut<Node>, shows: bool) {
    let display = if shows { Display::Flex } else { Display::None };
    if node.display != display {
        node.display = display;
    }
}

type Place<'w, 's> = (
    Option<Res<'w, WorldViewport>>,
    Option<Res<'w, UiScale>>,
    Query<'w, 's, &'static Window, With<PrimaryWindow>>,
);

/// The upper left corner of the map in UI pixels.
fn corner((viewport, scale, windows): &Place) -> Option<Vec2> {
    let viewport = viewport.as_deref().filter(|view| view.size.x > 0)?;
    let factor = windows.single().ok()?.scale_factor() * scale.as_ref().map_or(1., |scale| scale.0);
    let corner = viewport.origin.as_vec2() / factor;
    corner.is_finite().then_some(corner)
}

// The place, the name and the picture follow one conversation and the screen around it.
#[allow(clippy::too_many_arguments)]
pub(super) fn project(
    owner: NonSend<HostOwner>,
    state: Res<State>,
    layouts: Option<Res<WindowLayouts>>,
    place: Place,
    mut portrait: ResMut<Portrait>,
    images: Option<ResMut<Assets<Image>>>,
    mut panels: Query<&mut Node, With<Panel>>,
    mut nodes: Query<&mut Node, Without<Panel>>,
    mut texts: Query<&mut Text>,
    mut pictures: Query<&mut ImageNode>,
) {
    let (Some(play), Some(widgets)) = (&owner.play, state.widgets) else {
        portrait.npc = None;
        portrait.shown = None;
        return;
    };
    let widgets = widgets.frame;
    let trading = play.link.npc_shop_is_open();
    if let Ok(mut node) = nodes.get_mut(widgets.options) {
        show(&mut node, trading);
    }
    let layout = layouts.as_ref().and_then(|layouts| layouts.0.get("npc"));
    for mut node in &mut panels {
        let at = corner(&place).map_or(Vec2::new(20., 60.), |at| at + Vec2::Y * OVER_THE_EDGE);
        // Without the trade column the same window is that much narrower.
        let widest = match layout {
            Some(layout) if !trading => px(layout.width() - layout.scaled(TRADE) - BEFORE_TRADE),
            _ => percent(96.),
        };
        if (node.left, node.top, node.max_width) != (px(at.x), px(at.y), widest) {
            (node.left, node.top, node.max_width) = (px(at.x), px(at.y), widest);
        }
    }
    let talks_to = play.link.npc_dialogue_panel().target.or_else(|| {
        let shop = play.link.npc_shop_panel().live.window.open;
        shop.map(|(npc, _)| npc)
    });
    // The NPC stays on the podium after it ended the conversation.
    if talks_to.is_some() && portrait.npc != talks_to {
        portrait.npc = talks_to;
        portrait.shown = None;
        if let Ok(mut picture) = pictures.get_mut(widgets.portrait) {
            picture.color = Color::NONE;
        }
    }
    let Some(npc) = portrait.npc else {
        return;
    };
    let name = play.view.actor_name(npc.identity);
    if let Ok(mut text) = texts.get_mut(widgets.name)
        && (name.is_some() || text.0.is_empty())
    {
        let name = name.unwrap_or("NPC");
        if text.0 != name {
            text.0 = name.to_owned();
        }
    }
    if let Some((artwork, pixels)) = portrait.task.as_mut().and_then(check_ready) {
        portrait.task = None;
        portrait.artwork = artwork;
        let current = portrait
            .shown
            .as_ref()
            .is_some_and(|(entity, _)| *entity == widgets.portrait);
        if current
            && let (Some(pixels), Some(mut images)) = (pixels, images)
            && let Ok(mut picture) = pictures.get_mut(widgets.portrait)
        {
            *picture = ImageNode::new(images.add(image(pixels)));
        }
    }
    let wanted = play
        .view
        .inspection_preview(&play.link, npc)
        .map(|look| (widgets.portrait, look));
    if portrait.task.is_none()
        && portrait.shown != wanted
        && let Some((_, look)) = &wanted
    {
        let look = look.clone();
        let artwork = portrait.artwork.take();
        portrait.task = Some(pool().spawn(async move { draw(artwork, &look) }));
        portrait.shown = wanted;
    }
}

fn pool() -> &'static IoTaskPool {
    IoTaskPool::get_or_init(|| bevy_tasks::TaskPoolBuilder::new().num_threads(1).build())
}

fn draw(artwork: Option<Artwork>, look: &OutfitPortrait) -> Drawn {
    let mut artwork = artwork.or_else(|| {
        let root = std::env::var_os(crate::map::ASSET_DIR_ENV)?;
        Artwork::load(std::path::Path::new(&root)).ok()
    });
    let pixels = artwork.as_mut().and_then(|art| {
        art.draw_portrait(look.look_type, look.addons, look.colours)
            .ok()
    });
    (artwork, pixels.map(cut_out))
}

/// Clears the ground that `draw_portrait` fills in around the outfit.
fn cut_out(mut pixels: Vec<u8>) -> Vec<u8> {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        if *pixel == [32; 4] {
            *pixel = [0; 4];
        } else {
            pixel[3] = 255;
        }
    }
    pixels
}

fn image(pixels: Vec<u8>) -> Image {
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    Image::new(
        Extent3d {
            width: SIDE,
            height: SIDE,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        TextureFormat::Bgra8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bevy_shell::{
        game_ui::parts::draw_pictures,
        local_art::tests::{TestResult, cells, window_app, write},
    };

    #[test]
    fn the_podium_and_the_ribbon_come_from_the_folder_of_the_player() -> TestResult {
        for present in [true, false] {
            let folder = tempfile::tempdir()?;
            if present {
                write(folder.path(), PODIUM.art)?;
                write(folder.path(), RIBBON.art)?;
            }
            let (mut app, skins) = window_app(folder.path());
            draw_pictures(&mut app);
            let panel = app.world_mut().spawn(Node::default()).id();
            build(&mut app.world_mut().commands(), &skins, panel, 1, true);
            app.world_mut().flush();
            app.update();
            let drawn = [PODIUM.art, RIBBON.art].map(|art| cells(&app, panel, art));
            let expected = if present {
                [
                    vec![Rect::new(0., 0., 65., 67.)],
                    vec![Rect::new(16., 0., 186., 27.)],
                ]
            } else {
                [Vec::new(), Vec::new()]
            };
            assert_eq!(drawn, expected);
        }
        Ok(())
    }

    #[test]
    fn the_ground_around_the_outfit_is_clear() {
        let pixels = vec![32, 32, 32, 32, 9, 8, 7, 40];
        assert_eq!(cut_out(pixels), [0, 0, 0, 0, 9, 8, 7, 255]);
    }
}
