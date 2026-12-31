//! The left column: the chosen weapon, the filters, the search and the grid of weapons.
use super::{
    art,
    filters::{CATEGORIES, Change},
    parts::{
        Cells, FillCell, ListSpec, Picture, SearchSpec, Tile, combo, list, mark, search, tile,
    },
    shell::{LEFT, boxed, button, group, hover, label, metal, press, star},
    wording::grouped,
    *,
};
use bevy::text::EditableText;
use oteryn_client_runtime::weapon_proficiency::ProficiencyCatalogueEntry as Entry;
use oteryn_client_ui::weapon_proficiency::{mastery_target, progress_level};

/// OTClient's cells of 34 pixels with a gap of 3, five to a row.
const CELL: Vec2 = Vec2::new(37., 37.);
/// A weapon shows at most this many stars.
const STARS: usize = 7;

#[derive(PartialEq)]
struct Item {
    key: String,
    name: String,
    stars: usize,
    mastered: bool,
    experience: u32,
    /// The experience of the next level, or the last one.
    goal: u32,
}
/// What a cell of the grid shows of a weapon.
#[derive(PartialEq)]
struct Look {
    definition: u32,
    stars: usize,
    mastered: bool,
}
pub(super) struct Left {
    item: Region<Option<Item>>,
    /// The row of page buttons under the weapon.
    pub pages: Entity,
    toggles: [Entity; 4],
    pub list: Entity,
    shown: Vec<Look>,
}
/// Empties the search field next to it.
#[derive(Component)]
struct Clear(pub Entity);

pub(super) fn mastered(entry: &Entry) -> bool {
    entry.experience >= mastery_target(entry)
}

pub(super) fn build(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    filters: &filters::Filters,
) -> Left {
    let item = boxed(
        commands,
        skins,
        parent,
        Node {
            width: px(LEFT),
            height: px(153.),
            margin: UiRect::bottom(px(5.)),
            flex_shrink: 0.,
            padding: px(1.).all(),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            overflow: Overflow::clip(),
            ..default()
        },
    );
    commands
        .entity(item)
        .try_insert(Name::new("proficiency.item"));
    let pages = group(
        commands,
        parent,
        Node {
            display: Display::None,
            width: percent(100.),
            height: px(25.),
            margin: UiRect::bottom(px(5.)),
            flex_shrink: 0.,
            column_gap: px(5.),
            ..default()
        },
    );
    commands
        .entity(pages)
        .try_insert(Name::new("proficiency.pages"));
    let row = |commands: &mut Commands| {
        group(
            commands,
            parent,
            Node {
                width: percent(100.),
                height: px(20.),
                flex_shrink: 0.,
                column_gap: px(5.),
                ..default()
            },
        )
    };
    let line = row(commands);
    let toggles = Change::TOGGLES.map(|(change, caption, hint)| {
        let toggle = button(
            commands,
            skins,
            line,
            Kind::Filter(change),
            oteryn_client_ui::localization::tr(caption),
            47.,
            true,
        );
        hover(commands, toggle, oteryn_client_ui::localization::tr(hint));
        toggle
    });
    let options = CATEGORIES
        .map(|(caption, _)| oteryn_client_ui::localization::tr(caption).to_owned())
        .to_vec();
    let category = combo(commands, skins, parent, options, filters.category, LEFT);
    commands.entity(category).observe(categorised);

    let line = row(commands);
    let field = search(
        commands,
        skins,
        line,
        SearchSpec {
            width: px(LEFT - 25.),
            ..default()
        },
    );
    commands.entity(field).observe(searched);
    hover(commands, field, tr!("Type to search"));
    clear_button(commands, skins, line, field);

    let holder = group(
        commands,
        parent,
        Node {
            width: percent(100.),
            flex_grow: 1.,
            flex_basis: px(0.),
            min_height: px(0.),
            flex_direction: FlexDirection::Column,
            ..default()
        },
    );
    let spec = ListSpec {
        cells: Cells::Tiles(CELL),
        count: 0,
        selected: None,
        remember: None,
    };
    let list = list(commands, holder, spec);
    commands.entity(list).observe(fill).observe(choose);
    Left {
        item: Region::new(item),
        pages,
        toggles,
        list,
        shown: Vec::new(),
    }
}

/// A button with a drawn cross.
fn clear_button(commands: &mut Commands, skins: &Skins, parent: Entity, field: Entity) {
    let entity = commands
        .spawn((
            oteryn_client_ui_bevy::button(skins.buttons.clone(), 20.),
            Name::new("Clear the search"),
            Clear(field),
            ChildOf(parent),
        ))
        .observe(cleared)
        .id();
    commands
        .entity(entity)
        .try_remove::<bevy::input_focus::tab_navigation::TabIndex>();
    hover(
        commands,
        entity,
        tr!("Clear all text from the search field."),
    );
    for step in 0..7 {
        for x in [step, 6 - step] {
            mark(
                commands,
                entity,
                Node {
                    position_type: PositionType::Absolute,
                    left: px(5. + x as f32),
                    top: px(5. + step as f32),
                    width: px(2.),
                    height: px(2.),
                    ..default()
                },
                Color::srgb_u8(210, 205, 193),
            );
        }
    }
}

impl Left {
    pub fn show(&mut self, commands: &mut Commands, draw: &Draw, lists: &mut Query<&mut List>) {
        let (skins, panel, state) = (draw.skins, draw.panel, draw.state);
        let next = panel.weapon_entry().map(|entry| Item {
            key: entry.weapon.clone(),
            name: entry.name.clone(),
            stars: progress_level(entry).min(STARS),
            mastered: mastered(entry),
            experience: entry.experience,
            goal: goal(entry),
        });
        let place = self.item.entity;
        self.item.show(commands, next, |commands, item| match item {
            Some(item) => describe(commands, skins, place, item),
            None => {
                let text = if panel.catalogue.is_some() {
                    tr!("Choose a weapon to see its perks.")
                } else {
                    ""
                };
                label(commands, skins, place, text, None);
            }
        });
        for (toggle, (change, ..)) in self.toggles.into_iter().zip(Change::TOGGLES) {
            press(commands, toggle, state.filters.pressed(change));
        }

        let Some(page) = &panel.catalogue else {
            return;
        };
        let looks: Vec<_> = state
            .order
            .iter()
            .map(|row| {
                let entry = &page.entries[*row];
                Look {
                    definition: entry.definition,
                    stars: progress_level(entry).min(STARS),
                    mastered: mastered(entry),
                }
            })
            .collect();
        let chosen = state.wanted.unwrap_or(panel.weapon);
        let selected = looks.iter().position(|look| look.definition == chosen);
        let Ok(mut list) = lists.get_mut(self.list) else {
            // Built in this frame; the next one finds it.
            commands.queue(|world: &mut World| world.resource_mut::<State>().dirty = true);
            return;
        };
        if self.shown != looks {
            list.show(looks.len(), selected);
            self.shown = looks;
        }
        if list.selected() != selected {
            list.select(selected);
        }
    }
}

/// The first threshold that is not reached, or the last one that counts.
fn goal(entry: &Entry) -> u32 {
    entry
        .thresholds
        .iter()
        .take(entry.levels.len() + 2)
        .copied()
        .find(|threshold| entry.experience < *threshold)
        .unwrap_or_else(|| mastery_target(entry))
}

fn describe(commands: &mut Commands, skins: &Skins, parent: Entity, item: &Item) {
    // The name is the caption of the box.
    let head = commands
        .spawn((
            Node {
                width: percent(100.),
                min_height: px(17.),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            BackgroundColor(Color::srgb_u8(54, 54, 54)),
            ChildOf(parent),
        ))
        .id();
    label(
        commands,
        skins,
        head,
        item.name.clone(),
        Some(Color::srgb_u8(144, 144, 144)),
    );
    let plate = group(
        commands,
        parent,
        Node {
            width: px(190.),
            height: px(84.),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            row_gap: px(6.),
            ..default()
        },
    );
    let ground = boxed(
        commands,
        skins,
        plate,
        Node {
            position_type: PositionType::Absolute,
            left: px(0.),
            top: px(0.),
            width: percent(100.),
            height: percent(100.),
            ..default()
        },
    );
    banner(commands, plate, ground, art::banner(item.stars));
    parts::picture(
        commands,
        skins,
        plate,
        &Picture::item_key(&item.key, 1),
        32.,
    );
    // The room of the stars stays when the banner brings its own.
    let line = group(
        commands,
        plate,
        Node {
            height: px(12.),
            ..default()
        },
    );
    let row = group(
        commands,
        line,
        Node {
            column_gap: px(4.),
            ..default()
        },
    );
    for _ in 0..item.stars {
        star(commands, row, 12., metal(item.mastered));
    }
    if let Some(stars) = art::banner_stars(item.stars, item.mastered) {
        banner(commands, plate, row, stars);
    }
    let experience = format!("{} / {}", grouped(item.experience), grouped(item.goal));
    let experience = label(commands, skins, parent, experience, None);
    commands
        .entity(experience)
        .entry::<Node>()
        .and_modify(|mut node| node.margin = px(8.).vertical());
    let rest = if item.mastered {
        tr!("Mastery achieved").into()
    } else {
        lfmt!(
            "{} XP for next level",
            grouped(item.goal.saturating_sub(item.experience))
        )
    };
    label(commands, skins, parent, rest, None);
}

/// A picture as large as the plate. Its field for the weapon is 6 pixels lower and 3 further left
/// than the weapon stands here.
fn banner(commands: &mut Commands, plate: Entity, built_in: Entity, picture: parts::LocalPicture) {
    let drawn = parts::local_over(commands, plate, built_in, picture, 190., Color::WHITE);
    commands
        .entity(drawn)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.position_type = PositionType::Absolute;
            node.left = px(3.);
            node.top = px(-6.);
        });
}

fn fill(event: On<FillCell>, state: Res<State>, skins: Res<Skins>, mut commands: Commands) {
    let entry = state
        .order
        .get(event.index)
        .zip(state.snapshot.as_ref())
        .and_then(|(row, panel)| panel.catalogue.as_ref()?.entries.get(*row));
    let Some(entry) = entry else { return };
    let frame = tile(
        &mut commands,
        &skins,
        event.cell,
        Tile {
            picture: Picture::item_key(&entry.weapon, 1),
            hover: entry.name.clone(),
            ..default()
        },
    );
    let stars = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: px(0.),
                bottom: px(1.),
                width: percent(100.),
                justify_content: JustifyContent::Center,
                ..default()
            },
            ZIndex(3),
            bevy::picking::Pickable::IGNORE,
            ChildOf(frame),
        ))
        .id();
    for _ in 0..progress_level(entry).min(STARS) {
        star(&mut commands, stars, 5., metal(mastered(entry)));
    }
}

fn choose(
    event: On<ValueChange<usize>>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<State>,
) {
    if guard.allows(event.source)
        && let Some(row) = state.order.get(event.value).copied()
    {
        perform(&mut owner, &mut state, Kind::Weapon(row));
    }
}
fn categorised(
    event: On<ValueChange<usize>>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<State>,
) {
    if guard.allows(event.source) {
        let change = Change::Category(event.value);
        perform(&mut owner, &mut state, Kind::Filter(change));
    }
}
fn searched(event: On<ValueChange<String>>, mut state: ResMut<State>) {
    state.search.clone_from(&event.value);
    state.top = true;
    state.dirty = true;
}
fn cleared(
    event: On<Activate>,
    guard: ModalGuard,
    buttons: Query<&Clear>,
    mut fields: Query<&mut EditableText>,
) {
    if guard.allows(event.entity)
        && let Ok(Clear(field)) = buttons.get(event.entity)
        && let Ok(mut field) = fields.get_mut(*field)
    {
        field.editor_mut().set_text("");
    }
}
