//! What stands on the ground: the tinted areas, the marks and the player.
use super::{
    super::{art, parts::HoverText, satellite_map::marker_icon},
    terrain::Canvas,
    *,
};
use crate::bevy_shell::ui::sheet;
use crate::play::feature_local_minimap::input::AtlasFlagIcon;
use oteryn_client_runtime::cyclopedia_map::raid_warnings::Warning;

/// The world position of a mark.
#[derive(Component)]
pub struct Flag(pub (i32, i32));

/// The side of a mark, whose middle is the middle of its tile.
const SIDE: f32 = 11.;
/// The colours of neighbouring subareas, and those of raids.
const TINTS: [[u8; 4]; 6] = [
    [64, 115, 77, 82],
    [102, 102, 153, 82],
    [153, 102, 77, 82],
    [77, 128, 153, 82],
    [153, 128, 77, 82],
    [128, 77, 128, 82],
];
const RAID: [u8; 4] = [255, 128, 13, 153];
const SUBAREA_RAID: [u8; 4] = [242, 31, 20, 191];

/// What the tint was painted from.
#[derive(Default, PartialEq)]
pub struct Painted {
    tint: Option<Entity>,
    sight: Sight,
    area: Option<u32>,
    revision: u64,
    runs: usize,
    atlas: Option<usize>,
    raids: Vec<Warning>,
}

pub fn tint(
    state: Res<State>,
    mut painted: Local<Painted>,
    mut images: ResMut<Assets<Image>>,
    mut nodes: Query<(&mut ImageNode, &mut Node)>,
) {
    let Some(view) = state.view else {
        *painted = Painted::default();
        return;
    };
    let sight = state.sight();
    let atlas = &state.panel.geometry;
    let area = state
        .area()
        .filter(|area| atlas.selected == Some(*area) && atlas.floor == sight.floor);
    let all = state.panel.region_atlas.as_ref().filter(|_| state.areas);
    let now = Painted {
        tint: Some(view.tint),
        sight,
        area,
        revision: atlas.revision,
        runs: atlas.runs.len(),
        atlas: all.map(|page| page.runs.len()),
        raids: state
            .panel
            .raid_warnings
            .confirmed
            .clone()
            .unwrap_or_default(),
    };
    if *painted == now {
        return;
    }
    let Ok((mut image, mut node)) = nodes.get_mut(view.tint) else {
        return;
    };
    let ink = |region: Option<u32>, subarea: u32| {
        let raid =
            |subarea| region.is_some_and(|area| now.raids.contains(&Warning { area, subarea }));
        if raid(Some(subarea)) {
            SUBAREA_RAID
        } else if raid(None) {
            RAID
        } else {
            TINTS[subarea as usize % TINTS.len()]
        }
    };
    let shown = sight.size.cmpgt(UVec2::ZERO).all()
        && (all.is_some() || area.is_some() && !atlas.runs.is_empty());
    node.display = if shown { Display::Flex } else { Display::None };
    if shown {
        let mut canvas = Canvas::new(sight);
        if let Some(page) = all {
            let regions: std::collections::BTreeMap<u32, u32> = page
                .areas
                .iter()
                .map(|area| {
                    let own = area.parent == 0;
                    (area.id, if own { area.id } else { area.parent })
                })
                .collect();
            for run in page.runs.iter().filter(|run| run.floor == sight.floor) {
                let region = regions.get(&run.area).copied();
                let [x, y, end] = [run.x, run.y, run.end].map(i32::from);
                canvas.fill([x, y, end, y + 1], ink(region, run.area));
            }
        }
        if area.is_some() {
            for run in &atlas.runs {
                let [x, y, end] = [run.begin, run.y, run.end].map(i32::from);
                canvas.fill([x, y, end, y + 1], ink(state.region, run.subarea));
            }
        }
        [node.width, node.height] = [px(sight.size.x as f32), px(sight.size.y as f32)];
        image.image = images.add(canvas.image());
    }
    *painted = now;
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Spot {
    Flag(AtlasFlagIcon, String),
    /// An NPC or a house with its mark and its name.
    Place(u8, String),
    Interest,
}

/// The box of the "Filter Marks" area a mark belongs to.
pub fn mark_of(icon: AtlasFlagIcon) -> u8 {
    match icon {
        AtlasFlagIcon::Quest => QUEST,
        AtlasFlagIcon::Personal => PERSONAL,
        AtlasFlagIcon::Local(id) if id < QUEST => id,
        // The map draws an unknown icon as the first one.
        AtlasFlagIcon::Local(_) => 0,
    }
}

type Shown = (Entity, Vec<((i32, i32), Spot)>);

pub(super) fn marks(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    state: Res<State>,
    places: Res<places::Places>,
    mut shown: Local<Option<Shown>>,
) {
    let (Some(view), Some(play)) = (state.view, &owner.play) else {
        *shown = None;
        return;
    };
    let sight = state.sight();
    let edge = |(x, y): (i32, i32)| [x, y].map(|value| value.clamp(0, 65535) as u16);
    let [left, top] = edge(sight.tile(Vec2::splat(-SIDE)));
    let [right, bottom] = edge(sight.tile(sight.size.as_vec2() + SIDE));
    let mut spots = Vec::new();
    if state.marks != 0 {
        let bounds = [left, top, right, bottom];
        for (x, y, icon, label) in play.view.atlas_flags(bounds, sight.floor) {
            if state.marks & (1 << mark_of(icon)) != 0 {
                spots.push(((i32::from(x), i32::from(y)), Spot::Flag(icon, label)));
            }
        }
        let bounds = bounds.map(i32::from);
        for (at, mark, name) in places.within(state.marks, bounds, sight.floor) {
            spots.push((at, Spot::Place(mark, name.to_owned())));
        }
    }
    for (x, y, floor) in state.panel.map.iter().flat_map(|map| &map.visible) {
        if *floor == sight.floor && (left..=right).contains(x) && (top..=bottom).contains(y) {
            spots.push(((i32::from(*x), i32::from(*y)), Spot::Interest));
        }
    }
    let now = Some((view.marks, spots));
    if *shown == now {
        return;
    }
    commands.entity(view.marks).despawn_children();
    if let Some((_, spots)) = &now {
        for (at, spot) in spots {
            let flag = commands
                .spawn((
                    Flag(*at),
                    sheet::styled(
                        "cyclopedia.map.flag",
                        Node {
                            width: px(SIDE),
                            height: px(SIDE),
                            ..default()
                        },
                    ),
                    ChildOf(view.marks),
                ))
                .id();
            let hint = match spot {
                Spot::Flag(icon, label) => {
                    symbol(&mut commands, flag, mark_of(*icon));
                    label.as_str()
                }
                Spot::Place(mark, name) => {
                    picture(&mut commands, &skins.font, flag, *mark);
                    name.as_str()
                }
                Spot::Interest => {
                    commands.entity(flag).try_insert(
                        crate::bevy_shell::local_art::controls::Sign::new(
                            "images/icon-map-pointofinterest.png",
                            16,
                            16,
                        ),
                    );
                    commands
                        .spawn((
                            source::text("◆", source::font(skins.font.clone(), false)),
                            ChildOf(flag),
                        ))
                        .try_insert(sheet::text_color("cyclopedia.map.interest"));
                    caption("Point of interest")
                }
            };
            commands.entity(flag).try_insert(HoverText(hint.into()));
        }
    }
    *shown = now;
}

/// Draws the mark of any box of the "Filter Marks" area.
pub(super) fn picture(commands: &mut Commands, font: &Handle<Font>, parent: Entity, mark: u8) {
    let key = match mark {
        NPC => "npcs",
        HOUSE => "cyclo-houses",
        _ => return symbol(commands, parent, mark),
    };
    let drawing = art::fixed(commands, font, key, Vec2::splat(SIDE));
    commands
        .entity(drawing)
        .try_insert((Pickable::IGNORE, ChildOf(parent)));
}

/// Draws a mark, 8 px in both directions.
pub fn symbol(commands: &mut Commands, parent: Entity, mark: u8) {
    if mark < QUEST {
        marker_icon(commands, parent, mark);
        return;
    }
    let drawing = commands
        .spawn((sheet::named("map.mark"), Pickable::IGNORE, ChildOf(parent)))
        .id();
    // A quest has an upright cross and a mark the player noted a slanted one.
    let dots: Vec<(f32, f32)> = (0u8..4)
        .map(|step| f32::from(step) * 2.)
        .flat_map(|step| {
            if mark == QUEST {
                [(step, 3.), (3., step)]
            } else {
                [(step, step), (step, 6. - step)]
            }
        })
        .collect();
    for (left, top) in dots {
        commands.spawn((
            sheet::styled(
                "map.mark.pixel",
                Node {
                    left: px(left),
                    top: px(top),
                    ..default()
                },
            ),
            sheet::background("map.mark.pixel"),
            Pickable::IGNORE,
            ChildOf(drawing),
        ));
    }
}

/// Keeps the marks and the player's cross on their tiles.
pub fn place(
    state: Res<State>,
    mut flags: Query<(&Flag, &mut Node)>,
    mut crosses: Query<&mut Node, Without<Flag>>,
    mut colors: Query<&mut BackgroundColor>,
    mut pictures: Query<(&ChildOf, &mut ImageNode)>,
) {
    let (Some(view), Some((x, y, _))) = (state.view, state.player) else {
        return;
    };
    let sight = state.sight();
    let corner = |(x, y): (i32, i32)| {
        let middle = sight.point(f64::from(x) + 0.5, f64::from(y) + 0.5);
        (middle - SIDE / 2.).round()
    };
    for (flag, mut node) in &mut flags {
        let at = corner(flag.0);
        if [node.left, node.top] != [px(at.x), px(at.y)] {
            [node.left, node.top] = [px(at.x), px(at.y)];
        }
    }
    if let Ok(mut node) = crosses.get_mut(view.cross) {
        let at = corner((x, y));
        let display = if state.floor > SEA {
            Display::None
        } else {
            Display::Flex
        };
        if node.display != display || [node.left, node.top] != [px(at.x), px(at.y)] {
            node.display = display;
            [node.left, node.top] = [px(at.x), px(at.y)];
        }
    }
    let ink = Color::srgba_u8(255, 255, 255, if state.floor < SEA { 128 } else { 255 });
    for bar in view.bars {
        if let Ok(mut color) = colors.get_mut(bar)
            && color.0 != ink
        {
            color.0 = ink;
        }
    }
    for (parent, mut picture) in &mut pictures {
        if parent.parent() == view.cross && picture.color != ink {
            picture.color = ink;
        }
    }
}
