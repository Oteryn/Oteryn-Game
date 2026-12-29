//! Local list preferences and actions over authoritative contacts and presence.
use super::*;
use crate::play::VipSort;
use bevy::{
    asset::RenderAssetUsages,
    picking::{events::PointerClick, pointer::PointerButton},
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use oteryn_session::VipPresenceStatus;

fn sort_label(sort: VipSort) -> &'static str {
    match sort {
        VipSort::Name => "Sort: Name",
        VipSort::Status => "Sort: Status",
        VipSort::Icon => "Sort: Icon",
    }
}
/// The list menu changes the saved list settings, as the reference does.
pub(super) fn change(owner: &mut HostOwner, command: Action) {
    let mut preferences = owner.settings.preferences.clone();
    let list = &mut preferences.vip_list;
    match command {
        Action::Sort => {
            list.sort = match list.sort {
                VipSort::Name => VipSort::Status,
                VipSort::Status => VipSort::Icon,
                VipSort::Icon => VipSort::Name,
            }
        }
        Action::HideOffline => list.hide_offline = !list.hide_offline,
        Action::Grouped => list.grouped = !list.grouped,
        _ => return,
    }
    owner.settings.apply(preferences);
}
/// The heading over the members of one group (viplist.otui, `VipGroupList`).
#[derive(Component)]
pub(super) struct GroupHeading {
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
            Name::new("vip.group_heading"),
            source::text(name, font),
            TextColor(Color::srgb_u8(247, 247, 247)),
            Node {
                width: percent(100.),
                margin: UiRect::top(px(3.)),
                border: UiRect::bottom(px(1.)),
                overflow: Overflow::clip_x(),
                flex_shrink: 0.,
                ..default()
            },
            BorderColor::all(Color::srgb_u8(120, 120, 120)),
            Pickable::IGNORE,
        ))
        .try_insert(TextLayout::linebreak(bevy::text::LineBreak::NoWrap))
        .id()
}
#[derive(Resource, Default)]
pub(super) struct Preferences {
    pub context: Option<(u64, u64, u64)>,
    atlas: Handle<Image>,
}
#[derive(Component)]
pub(super) struct Icon(pub u64);
#[derive(Component)]
pub(super) struct Caption(bool);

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
pub(super) fn setup(
    mut commands: Commands,
    skins: Res<Skins>,
    menus: Query<Entity, With<view::ListMenu>>,
    mut images: ResMut<Assets<Image>>,
    mut preferences: ResMut<Preferences>,
) {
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
    for (label, action, id, width, hide) in [
        (
            "Sort: Status",
            Action::Sort,
            "vip.sort",
            view::MENU_WIDTH,
            false,
        ),
        (
            "Hide offline",
            Action::HideOffline,
            "vip.hide_offline",
            view::MENU_WIDTH,
            true,
        ),
    ] {
        let entity = button(
            &mut commands,
            &skins,
            Control {
                generation: 0,
                revision: 0,
                command: action,
            },
            label,
            width,
            id,
        );
        let caption = commands
            .spawn((
                Caption(hide),
                source::button_caption(label, skins.font.clone()),
            ))
            .id();
        commands
            .entity(entity)
            .despawn_children()
            .add_child(caption)
            .observe(view::close_list_menu);
        for menu in &menus {
            commands.entity(menu).add_child(entity);
        }
    }
    let toggle = button(
        &mut commands,
        &skins,
        Control {
            generation: 0,
            revision: 0,
            command: Action::Grouped,
        },
        "Toggle grouped display",
        view::MENU_WIDTH,
        "vip.grouped",
    );
    commands.entity(toggle).observe(view::close_list_menu);
    for menu in &menus {
        commands.entity(menu).add_child(toggle);
    }
}

pub(super) fn click(
    event: On<PointerClick>,
    guard: ModalGuard,
    controls: Query<&Control>,
    owner: NonSend<HostOwner>,
    mut preferences: ResMut<Preferences>,
) {
    if !guard.allows(event.entity) || !available(&owner) {
        return;
    }
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    let Some(play) = &owner.play else {
        return;
    };
    let panel = play.link.vip_panel();
    if control.generation != owner.generation()
        || control.revision != panel.revision
        || panel.pending
    {
        return;
    }
    let Action::Edit(entry) = control.command else {
        return;
    };
    if view::button_role(&owner, event.button) == PointerButton::Secondary {
        preferences.context = Some((owner.generation(), panel.revision, entry));
    }
}

// Independent ECS roles: list ordering, artwork, captions and the contextual action strip.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    regions: Res<super::super::super::GameRegions>,
    mut preferences: ResMut<Preferences>,
    mut rows: Query<(Entity, &Row, &mut Node)>,
    lists: Query<(Entity, &Children), With<List>>,
    headings: Query<(Entity, &GroupHeading)>,
    mut icons: Query<(&Icon, &mut ImageNode)>,
    mut captions: Query<(&Caption, &mut Text)>,
    mut menu: Local<Option<(((u64, u64, u64), bool), Entity)>>,
) {
    let Some(play) = &owner.play else {
        preferences.context = None;
        if let Some((_, entity)) = menu.take() {
            commands.entity(entity).despawn();
        }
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
            snapshot
                .as_ref()?
                .groups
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
            .filter(|id| *id <= 19);
        let rect = id.map(|id| Rect::new(f32::from(id) * 12., 0., f32::from(id + 1) * 12., 12.));
        let color = if id.is_some() {
            Color::WHITE
        } else {
            Color::NONE
        };
        if image.image != preferences.atlas || image.rect != rect || image.color != color {
            image.image = preferences.atlas.clone();
            image.rect = rect;
            image.color = color;
        }
    }
    for (caption, mut text) in &mut captions {
        let label = if caption.0 {
            if settings.hide_offline {
                "Show offline"
            } else {
                "Hide offline"
            }
        } else {
            sort_label(settings.sort)
        };
        let label = vip_label(label);
        if text.0 != label {
            text.0 = label.into();
        }
    }
    if preferences
        .context
        .is_some_and(|(generation, revision, entry)| {
            generation != owner.generation()
                || revision != panel.revision
                || panel.pending
                || !available(&owner)
                || !snapshot
                    .as_ref()
                    .is_some_and(|s| s.entries.iter().any(|c| c.entry == entry))
        })
    {
        preferences.context = None;
    }
    let owns_channel = play.link.vip_private_channel_available();
    let context = preferences.context.map(|key| (key, owns_channel));
    if menu.as_ref().map(|(key, _)| *key) != context {
        if let Some((_, entity)) = menu.take() {
            commands.entity(entity).despawn();
        }
        if let Some((generation, revision, entry)) = preferences.context {
            let root = commands
                .spawn((
                    Name::new("vip.menu"),
                    Node {
                        flex_wrap: FlexWrap::Wrap,
                        column_gap: px(3.),
                        ..default()
                    },
                ))
                .id();
            for (label, command) in [
                ("Message", Action::Message(entry)),
                ("Copy name", Action::CopyName(entry)),
                ("Invite to private chat", Action::Invite(entry)),
                ("Exclude from private chat", Action::Exclude(entry)),
                ("Edit", Action::Edit(entry)),
                ("Withdraw consent", Action::Withdraw(entry)),
                ("Remove", Action::Remove(entry)),
                ("Add", Action::Add),
                ("Close", Action::MenuClose),
            ] {
                if matches!(command, Action::Invite(_) | Action::Exclude(_)) && !owns_channel {
                    continue;
                }
                let entity = button(
                    &mut commands,
                    &skins,
                    Control {
                        generation,
                        revision,
                        command,
                    },
                    label,
                    if matches!(
                        command,
                        Action::Withdraw(_)
                            | Action::Invite(_)
                            | Action::Exclude(_)
                            | Action::CopyName(_)
                    ) {
                        115.
                    } else {
                        45.
                    },
                    match command {
                        Action::Invite(_) => "vip.channel.invite",
                        Action::Exclude(_) => "vip.channel.exclude",
                        Action::CopyName(_) => "vip.copy",
                        Action::Message(_) => "vip.message",
                        Action::Withdraw(_) => "vip.menu.withdraw",
                        _ => "vip.menu.action",
                    },
                );
                commands.entity(root).add_child(entity);
            }
            commands.entity(regions.vip).add_child(root);
            *menu = Some((((generation, revision, entry), owns_channel), root));
        }
    }
}
