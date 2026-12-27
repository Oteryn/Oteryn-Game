//! Expanded view. The actor catalogue owns live values. Detail pages supply
//! premium and profession metadata only. Casting stays in the journal.
use super::*;
use bevy::ui_widgets::{Button, ScrollArea};
use oteryn_client_runtime::spell_catalog::spellbook_details::{DetailedSpell, PAGE_SIZE};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[derive(Component)]
pub(super) struct Overlay(Entity);
#[derive(Component)]
pub(super) struct List;
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Choice {
    Back,
    Select(u32),
    Group(u32),
    Family(u8),
    Premium(Option<bool>),
    Level,
    Mine,
    Available,
    Clear,
    Retry,
}
#[derive(Default, Clone, PartialEq, Eq)]
struct Filters {
    level: bool,
    mine: bool,
    available: bool,
    family: u8,
    premium: Option<bool>,
    group: u32,
    search: String,
}
fn family(vocation: u8) -> u8 {
    if vocation < 2 {
        vocation
    } else {
        vocation & !1
    }
}
impl Filters {
    fn accepts(
        &self,
        entry: &SpellCatalogEntry,
        mask: u16,
        premium: Option<bool>,
        level: Option<u32>,
        own: Option<u8>,
    ) -> bool {
        level_allowed(entry.level, level, self.level)
            && matches_search(&entry.name, &entry.words, &self.search)
            && (self.group == 0 || entry.cooldown_groups.contains(&self.group))
            && (self.premium.is_none() || self.premium == premium)
            && (!self.mine
                || own.is_some_and(|id| (1..=11).contains(&id) && mask & (1 << (id - 1)) != 0))
            && (self.family == 0
                || (1..=11).any(|id| family(id) == self.family && mask & (1 << (id - 1)) != 0))
    }
}
#[derive(Default, PartialEq)]
struct Snapshot {
    entries: Vec<(u32, String, String, Option<u8>)>,
    card: Card,
    description: String,
    filters: Filters,
    selected: Option<u32>,
    status: String,
    level: Option<u32>,
    vocation: Option<u8>,
    premium_available: bool,
    retry: bool,
}
#[derive(Default)]
pub(super) struct Browser {
    filters: Filters,
    selection: Option<u32>,
    start: usize,
    last: Option<Instant>,
    drawn: Option<Snapshot>,
    details: BTreeMap<u32, DetailedSpell>,
    next: u16,
    waiting: bool,
    failed: bool,
    reset: bool,
    scroll: f32,
}
impl Browser {
    pub(super) fn new(level: bool, search: &str, start: usize) -> Self {
        Self {
            filters: Filters {
                level,
                search: search.trim().to_lowercase(),
                ..default()
            },
            start,
            ..default()
        }
    }
}
pub(super) fn choose(dock: &mut Dock, choice: Choice) {
    if choice == Choice::Back {
        dock.expanded = None;
        return;
    }
    let Some(b) = dock.expanded.as_mut() else {
        return;
    };
    b.last = None;
    match choice {
        Choice::Select(id) => {
            b.selection = Some(id);
            return;
        }
        Choice::Group(g) => b.filters.group = g,
        Choice::Family(id) => b.filters.family = id,
        Choice::Premium(p) => b.filters.premium = p,
        Choice::Level => b.filters.level = !b.filters.level,
        Choice::Available => b.filters.available = !b.filters.available,
        Choice::Mine => b.filters.mine = !b.filters.mine,
        Choice::Clear => b.filters = default(),
        Choice::Retry => {
            b.failed = false;
            b.reset = true;
            b.next = 0;
            b.details.clear();
        }
        Choice::Back => return,
    }
    b.start = 0;
    b.scroll = 0.;
    b.selection = None;
}
fn professions(entry: &SpellCatalogEntry) -> u16 {
    use oteryn_client_ui::spell_catalog::{VOCATIONS, professions};
    professions(entry)
        .iter()
        .filter_map(|v| VOCATIONS.iter().position(|key| key == v))
        .fold(0, |mask, id| mask | (1 << id))
}
// Catalogue eligibility and resources only. Targets, inventory and
// temporary cooldowns remain the responsibility of the action bar.
fn affordable(e: &SpellCatalogEntry, vitals: Option<&oteryn_session::ActorVitals>) -> bool {
    if !e.available || !e.learned || e.rune_item.is_some() {
        return false;
    }
    let Some(v) = vitals else { return false };
    let mana = if e.mana_percent {
        u64::from(v.max_mana) * u64::from(e.mana) / 100
    } else {
        u64::from(e.mana)
    };
    u64::from(v.mana) >= mana && v.soul >= e.soul
}

fn step(b: &mut Browser, down: bool) {
    let Some(view) = &b.drawn else { return };
    let Some(i) = view
        .entries
        .iter()
        .position(|row| Some(row.0) == b.selection)
    else {
        return;
    };
    let next = if down {
        (i + 1).min(view.entries.len() - 1)
    } else {
        i.saturating_sub(1)
    };
    if next != i {
        b.selection = Some(view.entries[next].0);
        let y = next as f32 * 36.;
        b.scroll = b.scroll.min(y).max(y - 7. * 36.);
        b.last = None;
    }
}

fn snapshot(b: &mut Browser, link: &crate::play::PlayLink) -> Snapshot {
    let book = link.spellbook_state();
    let catalog = link.spell_catalog_panel();
    let mut snap = Snapshot {
        filters: b.filters.clone(),
        level: link.spellbook_actor_level(),
        vocation: link.own_hud_vocation().0,
        premium_available: book.selected && (book.filter == Default::default() || b.reset),
        ..default()
    };
    // At most one page per poll. Never cycle a failed request or silently
    // replace an existing journal filter.
    if book.selected {
        let custom = book.filter != Default::default() && !b.reset;
        if book.pending.is_none() && !custom {
            if let Some(page) = book.page.as_ref().filter(|p| {
                p.page == b.next && book.confirmed_filter.as_ref() == Some(&Default::default())
            }) {
                for detail in &page.entries {
                    b.details.insert(detail.spell.cast_index, detail.clone());
                }
                b.next += 1;
                b.waiting = false;
            } else if b.waiting {
                b.failed = true;
                b.waiting = false;
            }
            let pages = book
                .page
                .as_ref()
                .map_or(1, |p| usize::from(p.total).div_ceil(PAGE_SIZE).clamp(1, 32));
            if !b.failed && usize::from(b.next) < pages && !book.open {
                b.waiting = link.spellbook_request(default(), b.next);
                b.failed = !b.waiting;
                b.reset = false;
            }
        }
        snap.retry = custom || b.failed;
        if custom {
            snap.status = tr("Journal filters active").into();
        } else if b.failed {
            snap.status = tr("Details unavailable").into();
        } else if b.waiting || book.pending.is_some() {
            snap.status = tr("Loading...").into();
        }
    }
    let mut rows: Vec<_> = catalog
        .catalog
        .entries()
        .iter()
        .filter(|_| catalog.selected)
        .collect();
    if rows.is_empty() {
        rows.extend(b.details.values().map(|d| &d.spell));
    }
    rows.sort_by(|a, b| (a.level, &a.name).cmp(&(b.level, &b.name)));
    let detail = |e: &SpellCatalogEntry| {
        b.details
            .get(&e.cast_index)
            .filter(|d| d.spell.name == e.name)
    };
    let mask = |e: &SpellCatalogEntry| detail(e).map_or_else(|| professions(e), |d| d.vocations);
    let vitals = link.actor_vitals();
    rows.retain(|e| {
        if b.filters.available && !affordable(e, vitals.as_ref()) {
            return false;
        }
        b.filters.accepts(
            e,
            mask(e),
            detail(e).map(|d| d.premium),
            snap.level,
            snap.vocation,
        )
    });
    let selected = rows
        .iter()
        .position(|e| Some(e.cast_index) == b.selection)
        .unwrap_or_else(|| b.start.min(rows.len().saturating_sub(1)));
    if let Some(e) = rows.get(selected) {
        if b.selection.is_none() {
            b.scroll = selected.saturating_sub(2) as f32 * 36.;
        }
        b.selection = Some(e.cast_index);
        snap.selected = b.selection;
        let mut shown = card(e);
        let bits = mask(e);
        if bits != 0 {
            shown.detail(
                "Vocation",
                (0..11)
                    .filter(|i| bits & (1 << i) != 0)
                    .map(|i| spell_term(SPELLBOOK_VOCATIONS[i + 1]))
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }
        if let Some(d) = detail(e) {
            shown.detail(
                "Premium",
                tr(if d.premium { "Yes" } else { "No" }).to_owned(),
            );
        }
        if let Some(info) = book
            .info
            .get(&e.cast_index)
            .or_else(|| catalog.info.get(&e.cast_index))
        {
            snap.description = info.description.clone().unwrap_or_default();
            let times = std::iter::once(info.cooldown_ms)
                .chain(info.group_cooldowns_ms.iter().map(|(_, ms)| *ms));
            shown.detail(
                "Cooldown",
                times
                    .map(|ms| format!("{}s", ms as f64 / 1000.))
                    .collect::<Vec<_>>()
                    .join(" / "),
            );
        }
        snap.card = shown;
    }
    snap.entries = rows
        .iter()
        .map(|e| {
            (
                e.cast_index,
                e.name.clone(),
                e.words.clone(),
                crate::spell::catalogue_icon_cell(e),
            )
        })
        .collect();
    snap
}
#[allow(clippy::too_many_arguments)]
pub(super) fn project(
    mut c: Commands,
    mut dock: ResMut<Dock>,
    owner: NonSend<HostOwner>,
    s: Res<Skins>,
    assets: Res<AssetServer>,
    roots: Query<(Entity, &Overlay)>,
    positions: Query<&ScrollPosition, With<List>>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    guard: ModalGuard,
    mut focus: ResMut<InputFocus>,
    search: Query<(), With<Search>>,
) {
    let root = roots.single().ok().map(|(id, _)| id);
    let active = dock.generation == Some(owner.generation()) && owner.play.is_some();
    if !active
        || root.is_some_and(|id| {
            guard.allows(id)
                && keys
                    .as_ref()
                    .is_some_and(|k| k.just_pressed(KeyCode::Escape))
        })
    {
        dock.expanded = None;
    }
    let Some(b) = dock.expanded.as_mut() else {
        if let Some(id) = root {
            c.entity(id).despawn();
        }
        return;
    };
    let Some(play) = &owner.play else { return };
    let movement = root.filter(|id| guard.allows(*id)).and_then(|_| {
        let k = keys.as_ref()?;
        match (
            k.just_pressed(KeyCode::ArrowUp),
            k.just_pressed(KeyCode::ArrowDown),
        ) {
            (true, false) => Some(false),
            (false, true) => Some(true),
            _ => None,
        }
    });
    if movement.is_none()
        && b.last
            .is_some_and(|t| t.elapsed() < Duration::from_millis(250))
    {
        return;
    }
    b.last = Some(Instant::now());
    if focus.get().is_some_and(|e| search.contains(e)) {
        focus.clear();
    }
    if b.selection.is_some()
        && let Ok(pos) = positions.single()
    {
        b.scroll = pos.0.y;
    }
    if let Some(down) = movement {
        step(b, down);
    }
    let view = snapshot(b, &play.link);
    if b.drawn.as_ref() == Some(&view) && root.is_some() {
        return;
    }
    let frame = if let Ok((_, layer)) = roots.single() {
        c.entity(layer.0).despawn_children();
        layer.0
    } else {
        spawn_frame(&mut c, &s)
    };
    render(&mut c, &s, &assets, &view, b.scroll, frame);
    b.drawn = Some(view);
}
fn check(
    c: &mut Commands,
    s: &Skins,
    parent: Entity,
    choice: Choice,
    caption: &str,
    active: bool,
    enabled: bool,
) {
    let id = c
        .spawn((
            Button,
            Action::Expanded(choice),
            TabIndex(0),
            Node {
                align_items: AlignItems::Center,
                height: px(14.),
                flex_shrink: 0.,
                column_gap: px(2.),
                padding: UiRect::right(px(5.)),
                ..default()
            },
        ))
        .id();
    if !enabled {
        c.entity(id).try_insert(bevy::ui::InteractionDisabled);
    }
    if active {
        c.entity(id).try_insert(bevy::ui::Checked);
    }
    let indicator = c
        .spawn(source::checkbox_indicator(if active {
            s.checked.clone()
        } else {
            s.unchecked.clone()
        }))
        .id();
    c.entity(parent).add_child(id);
    c.entity(id).add_child(indicator);
    let text = label(c, s, id, caption);
    if !enabled {
        c.entity(text)
            .try_insert(TextColor(Color::srgb_u8(132, 132, 132)));
    }
}
fn spawn_frame(c: &mut Commands, s: &Skins) -> Entity {
    let layer = c
        .spawn((
            super::super::GameModal,
            GlobalZIndex(159),
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .id();
    let frame = c
        .spawn((
            Name::new("spells.full"),
            BackgroundColor(Color::srgb_u8(66, 66, 66)),
            crate::bevy_shell::window_drag::DraggableDialog,
            source::frame(s.frame.clone(), [4., 17., 4., 4.]),
            Node {
                width: px(550.),
                height: px(400.),
                max_width: percent(98.),
                max_height: percent(96.),
                padding: UiRect {
                    top: px(36.),
                    bottom: px(16.),
                    left: px(16.),
                    right: px(16.),
                },
                row_gap: px(5.),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    source::dialog_caption(c, frame, tr("Spell List"), s.font.clone());
    // Frame slices and caption belong to the persistent frame, not the content
    // replaced on selection or arrival of the next page.
    let content = container(
        c,
        frame,
        Node {
            width: percent(100.),
            height: percent(100.),
            min_height: px(0.),
            flex_direction: FlexDirection::Column,
            row_gap: px(6.),
            ..default()
        },
        66,
    );
    c.entity(layer)
        .try_insert(Overlay(content))
        .add_child(frame);
    content
}
fn scrollbar(c: &mut Commands, parent: Entity, target: Entity) {
    use bevy::ui_widgets::{ControlOrientation, Scrollbar, ScrollbarThumb};
    let id = c
        .spawn((
            Scrollbar {
                target,
                orientation: ControlOrientation::Vertical,
                min_thumb_length: 12.,
            },
            Node {
                width: px(12.),
                flex_shrink: 0.,
                border: px(1.).all(),
                ..default()
            },
            BackgroundColor(Color::srgb_u8(37, 37, 37)),
            BorderColor::all(Color::srgb_u8(21, 21, 21)),
        ))
        .with_child((
            ScrollbarThumb {
                border: px(1.).all(),
                ..default()
            },
            BackgroundColor(Color::srgb_u8(96, 96, 96)),
            BorderColor::all(Color::srgb_u8(125, 125, 125)),
        ))
        .id();
    c.entity(parent).add_child(id);
}
fn render(
    c: &mut Commands,
    s: &Skins,
    assets: &AssetServer,
    snap: &Snapshot,
    y: f32,
    frame: Entity,
) {
    let body = container(
        c,
        frame,
        Node {
            flex_grow: 1.,
            min_height: px(0.),
            column_gap: px(8.),
            ..default()
        },
        57,
    );
    let left = container(
        c,
        body,
        Node {
            width: px(210.),
            flex_shrink: 0.,
            ..default()
        },
        38,
    );
    let list = container(
        c,
        left,
        Node {
            width: px(198.),
            flex_shrink: 0.,
            flex_direction: FlexDirection::Column,
            overflow: Overflow::scroll_y(),
            ..default()
        },
        36,
    );
    c.entity(list)
        .try_insert((List, ScrollArea, ScrollPosition(Vec2::new(0., y))));
    scrollbar(c, left, list);
    if snap.entries.is_empty() {
        label(
            c,
            s,
            list,
            if snap.status.is_empty() {
                tr("No matches")
            } else {
                &snap.status
            },
        );
    }
    for (i, (id, name, words, icon)) in snap.entries.iter().enumerate() {
        let selected = Some(*id) == snap.selected;
        let row = container(
            c,
            list,
            Node {
                height: px(36.),
                width: percent(100.),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                padding: UiRect::horizontal(px(3.)),
                column_gap: px(5.),
                overflow: Overflow::clip(),
                ..default()
            },
            if i % 2 == 0 { 47 } else { 54 },
        );
        c.entity(row)
            .try_insert((Button, Action::Expanded(Choice::Select(*id))));
        if selected {
            c.entity(row).try_insert((
                bevy::ui::Checked,
                BackgroundColor(Color::srgb_u8(76, 92, 111)),
            ));
        }
        if let Some(cell) = icon {
            let image = c
                .spawn((
                    spell_art::image(assets, *cell),
                    Pickable::IGNORE,
                    Node {
                        width: px(32.),
                        height: px(32.),
                        flex_shrink: 0.,
                        ..default()
                    },
                ))
                .id();
            c.entity(row).add_child(image);
        }
        let lines = c
            .spawn((
                Pickable::IGNORE,
                Node {
                    flex_direction: FlexDirection::Column,
                    min_width: px(0.),
                    ..default()
                },
            ))
            .id();
        c.entity(row).add_child(lines);
        let title = label(c, s, lines, name);
        if selected {
            c.entity(title).try_insert(TextColor(Color::WHITE));
        }
        let formula = label(c, s, lines, words);
        c.entity(formula)
            .try_insert(TextColor(Color::srgb_u8(217, 202, 161)));
    }
    let right = container(
        c,
        body,
        Node {
            flex_grow: 1.,
            min_width: px(0.),
            flex_direction: FlexDirection::Column,
            row_gap: px(3.),
            ..default()
        },
        57,
    );
    let detail_panel = container(
        c,
        right,
        Node {
            flex_grow: 1.,
            min_height: px(0.),
            ..default()
        },
        66,
    );
    let details = container(
        c,
        detail_panel,
        Node {
            flex_grow: 1.,
            min_width: px(0.),
            flex_basis: px(0.),
            min_height: px(0.),
            overflow: Overflow::scroll_y(),
            flex_direction: FlexDirection::Column,
            ..default()
        },
        66,
    );
    c.entity(details).try_insert(ScrollArea);
    if let Some(id) = snap.selected {
        c.entity(details)
            .try_insert(super::super::install::RememberScroll(
                "spell-description",
                id,
            ));
    }
    scrollbar(c, detail_panel, details);
    {
        let fields = [
            "Name",
            "Formula",
            "Vocation",
            "Group",
            "Type",
            "Cooldown",
            "Min Level",
            "Mana / SP",
            "Premium",
            "Description",
        ];
        for key in fields {
            let val = match key {
                "Name" => snap.card.title.as_str(),
                "Description" => snap.description.as_str(),
                _ => snap
                    .card
                    .fields
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map_or("", |(_, v)| v.as_str()),
            };
            let row = container(
                c,
                details,
                Node {
                    width: percent(100.),
                    min_height: px(18.),
                    flex_shrink: 0.,
                    padding: px(2.).all(),
                    column_gap: px(3.),
                    ..default()
                },
                66,
            );
            let k = label(
                c,
                s,
                row,
                &format!(
                    "{}:",
                    match key {
                        "Description" => tr("Description"),
                        "Min Level" => tr("Level"),
                        _ => tr(key),
                    }
                ),
            );
            c.entity(k).try_insert((
                TextLayout::justify(Justify::Right),
                Node {
                    width: px(82.),
                    flex_shrink: 0.,
                    ..default()
                },
            ));
            let v = label(
                c,
                s,
                row,
                if snap.selected.is_none() {
                    ""
                } else if val.is_empty() {
                    "—"
                } else {
                    val
                },
            );
            c.entity(v).try_insert((
                TextColor(Color::WHITE),
                TextLayout::default(),
                Node {
                    min_width: px(0.),
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    ..default()
                },
            ));
        }
    }
    let filters = container(
        c,
        right,
        Node {
            height: px(119.),
            flex_shrink: 0.,
            padding: UiRect::left(px(10.)),
            column_gap: px(3.),
            ..default()
        },
        66,
    );
    let group = |c: &mut Commands, title: &str| {
        let column = container(
            c,
            filters,
            Node {
                flex_grow: 1.,
                flex_basis: px(0.),
                min_width: px(0.),
                flex_direction: FlexDirection::Column,
                ..default()
            },
            66,
        );
        label(c, s, column, title);
        column
    };
    let f = &snap.filters;
    let any = tr("Any");
    let families = group(c, tr("Vocation"));
    for id in [0u8, 4, 2, 8, 6, 10] {
        check(
            c,
            s,
            families,
            Choice::Family(id),
            if id == 0 {
                any
            } else {
                spell_term(SPELLBOOK_VOCATIONS[id as usize])
            },
            f.family == id,
            true,
        );
    }
    let groups = group(c, tr("Group"));
    for id in 0..=3 {
        check(
            c,
            s,
            groups,
            Choice::Group(id),
            if id == 0 {
                any
            } else {
                spell_term(SPELLBOOK_GROUPS[id as usize])
            },
            f.group == id,
            true,
        );
    }
    let premium = group(c, tr("Premium"));
    for (p, name) in [
        (None, any),
        (Some(false), tr("No")),
        (Some(true), tr("Yes")),
    ] {
        check(
            c,
            s,
            premium,
            Choice::Premium(p),
            name,
            p == f.premium,
            p.is_none() || snap.premium_available,
        );
    }
    let polish =
        oteryn_client_ui::localization::current() == oteryn_client_ui::localization::Language::Pl;
    label(c, s, groups, if polish { "Czary" } else { "Spells" });
    check(
        c,
        s,
        groups,
        Choice::Available,
        if polish { "Dostępne" } else { "Available" },
        f.available,
        true,
    );
    let footer = container(
        c,
        frame,
        Node {
            height: px(23.),
            flex_shrink: 0.,
            column_gap: px(5.),
            align_items: AlignItems::Center,
            ..default()
        },
        57,
    );
    label(c, s, footer, &format!("{}:", tr("Filters")));
    for (choice, title, enabled, checked) in [
        (
            Choice::Level,
            tr("Level"),
            snap.level.is_some() || f.level,
            f.level,
        ),
        (
            Choice::Mine,
            tr("Vocation"),
            snap.vocation.is_some() || f.mine,
            f.mine,
        ),
    ] {
        let id = button(c, s, footer, title, Action::Expanded(choice), 64., 20.);
        if checked {
            c.entity(id).try_insert(bevy::ui::Checked);
        }
        if !enabled {
            c.entity(id).try_insert(bevy::ui::InteractionDisabled);
        }
    }
    let space = container(
        c,
        footer,
        Node {
            flex_grow: 1.,
            min_width: px(0.),
            overflow: Overflow::clip(),
            ..default()
        },
        66,
    );
    label(c, s, space, &snap.entries.len().to_string());
    let status = label(c, s, filters, &format!("{} {}", snap.status, f.search));
    c.entity(status).try_insert(Node {
        position_type: PositionType::Absolute,
        bottom: px(0.),
        left: px(10.),
        right: px(0.),
        overflow: Overflow::clip(),
        ..default()
    });
    if snap.retry {
        button(
            c,
            s,
            footer,
            tr("Load all"),
            Action::Expanded(Choice::Retry),
            92.,
            20.,
        );
    }
    button(
        c,
        s,
        footer,
        tr("Reset"),
        Action::Expanded(Choice::Clear),
        54.,
        20.,
    );
    button(c, s, footer, tr("Spellbook"), Action::Journal, 96., 20.);
    button(
        c,
        s,
        footer,
        tr("Close"),
        Action::Expanded(Choice::Back),
        64.,
        21.,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    fn spell() -> SpellCatalogEntry {
        SpellCatalogEntry {
            cast_index: 72,
            name: "Light".into(),
            words: "utevo lux".into(),
            level: 8,
            mana: 20,
            mana_percent: false,
            soul: 0,
            learned: true,
            available: true,
            cooldown_groups: vec![3, 4],
            rune_item: None,
            needs_direction: None,
            target_or_direction: None,
        }
    }

    #[test]
    fn affordable_checks_catalog_mana_and_soul() {
        let mut e = spell();
        let v = oteryn_session::ActorVitals {
            mana: 20,
            max_mana: 200,
            soul: 1,
            ..default()
        };
        assert!(!affordable(&e, None));
        assert!(affordable(&e, Some(&v)));
        e.mana_percent = true;
        assert!(!affordable(&e, Some(&v)));
        e.mana = 10;
        e.soul = 2;
        assert!(!affordable(&e, Some(&v)));
        e.soul = 1;
        assert!(affordable(&e, Some(&v)));
        e.available = false;
        assert!(!affordable(&e, Some(&v)));
        e.available = true;
        e.learned = false;
        assert!(!affordable(&e, Some(&v)));
    }

    #[test]
    fn arrows_follow_filtered_order_and_scroll() {
        let mut b = Browser {
            selection: Some(12),
            drawn: Some(Snapshot {
                entries: (1..=12)
                    .rev()
                    .map(|id| (id, String::new(), String::new(), None))
                    .collect(),
                ..default()
            }),
            ..default()
        };
        step(&mut b, false);
        assert_eq!(b.selection, Some(12));
        for _ in 0..15 {
            step(&mut b, true);
        }
        assert_eq!(b.selection, Some(1));
        assert_eq!(b.scroll, 144.);
        for _ in 0..15 {
            step(&mut b, false);
        }
        assert_eq!(b.scroll, 0.);
        assert_eq!(b.selection, Some(12));
    }

    #[test]
    fn spell_filters_use_the_exact_actor_and_promoted_vocation_family() {
        let f = Filters {
            family: 6,
            mine: true,
            available: false,
            level: true,
            premium: Some(false),
            group: 3,
            search: "lux".into(),
        };
        let e = spell();
        let elite = 1 << 6;
        assert!(f.accepts(&e, elite, Some(false), Some(8), Some(7)));
        assert!(!f.accepts(&e, elite, Some(false), Some(8), Some(6)));
        assert!(!f.accepts(&e, elite, Some(false), Some(7), Some(7)));
        assert!(!f.accepts(&e, elite, Some(true), Some(8), Some(7)));
        assert!(!f.accepts(&e, elite, None, Some(8), Some(7)));
        assert!(!f.accepts(&e, 1 << 10, Some(false), Some(8), Some(11)));
        let f = Filters {
            family: 10,
            group: 4,
            ..f
        };
        assert!(f.accepts(&e, 1 << 10, Some(false), Some(8), Some(11)));
    }

    #[test]
    fn spell_filters_are_independent_of_compact_state() {
        let mut dock = Dock {
            level_only: true,
            index: 4,
            search: "Light".into(),
            expanded: Some(Browser::new(true, "Light", 4)),
            ..default()
        };
        choose(&mut dock, Choice::Select(72));
        assert_eq!(dock.expanded.as_ref().and_then(|b| b.selection), Some(72));
        choose(&mut dock, Choice::Family(2));
        choose(&mut dock, Choice::Group(1));
        choose(&mut dock, Choice::Premium(Some(true)));
        assert!(dock.expanded.as_ref().is_some_and(|b| b.selection.is_none()
            && b.filters.family == 2
            && b.filters.group == 1
            && b.filters.premium == Some(true)));
        choose(&mut dock, Choice::Clear);
        assert!(
            dock.expanded
                .as_ref()
                .is_some_and(|b| b.filters == Filters::default())
        );
        choose(&mut dock, Choice::Back);
        assert!(dock.expanded.is_none() && dock.level_only);
        assert_eq!((dock.index, dock.search.as_str()), (4, "Light"));
    }
}
