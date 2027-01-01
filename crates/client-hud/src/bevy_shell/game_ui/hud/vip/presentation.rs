//! Local list preferences and actions over authoritative contacts and presence.
use super::*;
use crate::bevy_shell::ui::sheet;
use crate::{
    bevy_shell::local_art::{Art, LocalArt},
    play::VipSort,
};
use bevy::{
    asset::RenderAssetUsages,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use oteryn_session::VipPresenceStatus;

/// The list menu changes the saved list settings, as the reference does.
pub(super) fn change(owner: &mut HostOwner, command: Action) {
    let mut preferences = owner.settings.preferences.clone();
    let list = &mut preferences.vip_list;
    match command {
        Action::Sort(sort) => list.sort = sort,
        Action::HideOffline => list.hide_offline = !list.hide_offline,
        Action::Grouped => list.grouped = !list.grouped,
        _ => return,
    }
    owner.settings.apply(preferences);
}
/// The heading over the members of one group (viplist.otui, `VipGroupList`).
#[derive(Component)]
pub struct GroupHeading {
    group: Option<u8>,
    name: String,
}
fn heading(commands: &mut Commands, skins: &Skins, group: Option<u8>, name: &str) -> Entity {
    let mut font = source::font(skins.font.clone(), false);
    font.font_size = bevy::text::FontSize::Px(11.);
    commands
        .spawn((
            GroupHeading {
                group,
                name: name.to_owned(),
            },
            source::text(name, font),
            sheet::named("vip.group_heading"),
            sheet::border_color("vip.group_heading"),
        ))
        .try_insert(sheet::text_color("vip.group_heading"))
        .id()
}
#[derive(Resource, Default)]
pub struct Preferences {
    pub atlas: Handle<Image>,
    /// The first icons from the player's own strip.
    own: Option<Handle<Image>>,
}
/// Eleven cells, the empty one first, in the order of the icon numbers.
pub const OWN: Art = Art::new("images/creatures/vip-icons.png", 132, 12);
const OWN_ICONS: u8 = 11;
impl Preferences {
    /// The strip that holds this icon at `icon * 12`.
    pub fn strip(&self, icon: Option<u8>) -> &Handle<Image> {
        self.own
            .as_ref()
            .filter(|_| icon.is_some_and(|icon| icon < OWN_ICONS))
            .unwrap_or(&self.atlas)
    }
}
#[derive(Component)]
pub struct Icon(pub u64);
/// A picture to choose from in the "Edit VIP" window; its button is the parent.
#[derive(Component)]
pub struct IconChoice(pub u8);

fn cell(icon: u8) -> Rect {
    Rect::new(f32::from(icon) * 12., 0., f32::from(icon + 1) * 12., 12.)
}

/// Draws the pictures of the edit window and frames the chosen one.
pub fn show_choices(
    mut commands: Commands,
    state: Res<State>,
    preferences: Res<Preferences>,
    mut pictures: Query<(&IconChoice, &ChildOf, &mut ImageNode)>,
    framed: Query<Has<Outline>>,
) {
    let chosen = state.draft.as_ref().and_then(|draft| draft.icon);
    for (choice, button, mut image) in &mut pictures {
        let strip = preferences.strip(Some(choice.0));
        if image.image != *strip || image.rect.is_none() {
            image.image = strip.clone();
            image.rect = Some(cell(choice.0));
        }
        let selected = chosen == Some(choice.0);
        if framed.get(button.parent()).is_ok_and(|has| has != selected) {
            let mut button = commands.entity(button.parent());
            if selected {
                button.try_insert(Outline::new(px(1.), px(0.), source::TEXT_COLOR));
            } else {
                button.try_remove::<Outline>();
            }
        }
    }
}

// Original 5x7 pixel artwork: blank, heart, star, cross, shield, sword, flag,
// skull, crown, house, key, coin, diamond, sun, moon, tree, cup, book, bolt, eye.
const ART: [[u8; 7]; 20] = [
    [0; 7],
    [10, 31, 31, 31, 14, 14, 4],
    [4, 4, 31, 14, 14, 17, 0],
    [4, 4, 31, 4, 4, 4, 0],
    [31, 17, 17, 17, 10, 10, 4],
    [1, 3, 6, 28, 12, 10, 16],
    [16, 30, 31, 30, 16, 16, 16],
    [14, 31, 21, 31, 14, 14, 10],
    [17, 21, 31, 31, 31, 0, 0],
    [4, 14, 31, 17, 21, 21, 31],
    [12, 18, 18, 12, 4, 6, 4],
    [14, 17, 21, 21, 21, 17, 14],
    [4, 14, 31, 31, 14, 4, 0],
    [4, 21, 14, 31, 14, 21, 4],
    [6, 12, 24, 24, 24, 12, 6],
    [4, 14, 31, 14, 31, 4, 4],
    [31, 21, 21, 14, 4, 4, 14],
    [31, 21, 21, 31, 21, 21, 31],
    [6, 12, 8, 31, 2, 6, 12],
    [0, 14, 17, 21, 17, 14, 0],
];
pub fn setup(
    mut images: ResMut<Assets<Image>>,
    mut preferences: ResMut<Preferences>,
    local: Option<ResMut<LocalArt>>,
) {
    preferences.own = local.and_then(|mut local| local.get(&mut images, OWN));
    let mut pixels = vec![0; 240 * 12 * 4];
    for (icon, art) in ART.iter().enumerate() {
        for (y, bits) in art.iter().enumerate() {
            for x in 0..5 {
                if bits & (1 << (4 - x)) != 0 {
                    let offset = ((y + 2) * 240 + icon * 12 + x * 2 + 1) * 4;
                    pixels[offset..offset + 4].copy_from_slice(&[240, 200, 96, 255]);
                    pixels[offset + 4..offset + 8].copy_from_slice(&[240, 200, 96, 255]);
                }
            }
        }
    }
    preferences.atlas = images.add(Image::new(
        Extent3d {
            width: 240,
            height: 12,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    ));
}

/// List ordering and artwork.
pub fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    (preferences, skins): (Res<Preferences>, Res<Skins>),
    mut rows: Query<(Entity, &Row, &mut Node)>,
    lists: Query<(Entity, &Children), With<List>>,
    headings: Query<(Entity, &GroupHeading)>,
    mut icons: Query<(&Icon, &mut ImageNode)>,
) {
    let Some(play) = &owner.play else {
        return;
    };
    let settings = owner.settings.preferences.vip_list;
    let panel = play.link.vip_panel();
    let snapshot = Snapshot::read(&panel).ok();
    let presence = play.link.vip_presence_panel();
    let contacts: std::collections::HashMap<_, _> = snapshot
        .iter()
        .flat_map(|s| s.entries.iter())
        .map(|e| (e.entry, e))
        .collect();
    let statuses: std::collections::HashMap<_, _> = presence
        .presence
        .entries
        .iter()
        .map(|row| (row.entry, row.status))
        .collect();
    let status = |entry| statuses.get(&entry).copied();
    let rank = |entry| match status(entry) {
        Some(VipPresenceStatus::Online) => 0,
        Some(VipPresenceStatus::Offline) => 2,
        _ => 1,
    };
    let groups = snapshot
        .as_ref()
        .map(Snapshot::all_groups)
        .unwrap_or_default();
    let mut order = Vec::new();
    for (entity, row, mut node) in &mut rows {
        let Some(contact) = contacts.get(&row.entry).copied() else {
            continue;
        };
        let display =
            if settings.hide_offline && status(row.entry) == Some(VipPresenceStatus::Offline) {
                Display::None
            } else {
                Display::Flex
            };
        if node.display != display {
            node.display = display;
        }
        let group_name = row.group.and_then(|id| {
            groups
                .iter()
                .find(|group| group.group == id)
                .map(|group| group.name.as_str())
        });
        order.push((
            entity,
            contact,
            (group_name.is_none(), group_name, row.group),
            contact.name.to_lowercase(),
            display != Display::None,
        ));
    }
    order.sort_by(|(_, a, ga, name_a, _), (_, b, gb, name_b, _)| {
        let primary = match settings.sort {
            VipSort::Name => std::cmp::Ordering::Equal,
            VipSort::Status => rank(a.entry).cmp(&rank(b.entry)),
            VipSort::Icon => b.icon.cmp(&a.icon),
        };
        ga.cmp(gb)
            .then(primary)
            .then_with(|| name_a.cmp(name_b))
            .then_with(|| a.entry.cmp(&b.entry))
    });
    // One heading over each group with a member to show; the members without a group come last.
    let mut sections: Vec<(Option<u8>, &str)> = Vec::new();
    if settings.grouped {
        for (_, _, (_, name, group), _, shown) in &order {
            if *shown && sections.last().is_none_or(|(last, _)| last != group) {
                sections.push((*group, name.unwrap_or(vip_label("No Group"))));
            }
        }
    }
    let mut placed: std::collections::HashMap<_, _> = std::collections::HashMap::new();
    for (entity, heading) in &headings {
        if sections.contains(&(heading.group, heading.name.as_str())) {
            placed.insert(heading.group, entity);
        } else {
            commands.entity(entity).despawn();
        }
    }
    for (list, children) in &lists {
        let mut next: Vec<_> = children
            .iter()
            .filter(|entity| rows.get(*entity).is_err() && headings.get(*entity).is_err())
            .collect();
        for (entity, _, (_, _, group), _, shown) in &order {
            if *shown && let Some(at) = sections.iter().position(|(section, _)| section == group) {
                let (group, name) = sections.remove(at);
                next.push(
                    placed
                        .get(&group)
                        .copied()
                        .unwrap_or_else(|| heading(&mut commands, &skins, group, name)),
                );
            }
            next.push(*entity);
        }
        if children.iter().ne(next.iter().copied()) {
            commands.entity(list).replace_children(&next);
        }
    }
    for (icon, mut image) in &mut icons {
        let id = contacts
            .get(&icon.0)
            .and_then(|c| c.icon)
            .filter(|id| *id <= super::model::MOST_ICON);
        let rect = id.map(cell);
        let color = if id.is_some() {
            Color::WHITE
        } else {
            Color::NONE
        };
        let strip = preferences.strip(id);
        if image.image != *strip || image.rect != rect || image.color != color {
            image.image = strip.clone();
            image.rect = rect;
            image.color = color;
        }
    }
}
