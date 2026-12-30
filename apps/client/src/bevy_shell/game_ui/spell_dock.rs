//! Compact catalogue browser. Spell casting, assignments and advanced filters
//! stay in the shared journal, reachable through the expanded spell list.
#[cfg(test)]
mod batch28_dock;
mod full;
use super::{Sidebar, modal::ModalGuard, spell_art};
use crate::bevy_shell::{owner::HostOwner, ui::Skins};
use crate::play::feature_0287_actor_spell_catalog::view::{SPELLBOOK_GROUPS, SPELLBOOK_VOCATIONS};
use bevy::{
    input_focus::{InputFocus, tab_navigation::TabIndex},
    prelude::*,
    text::{EditableText, TextCursorStyle},
    ui_widgets::{Activate, Button, ScrollArea, TextInput},
};
use oteryn_client_ui::localization::tr;
use oteryn_client_ui_bevy as source;
use oteryn_session::spell_catalog::SpellCatalogEntry;
#[derive(Component)]
pub(super) struct Root;
#[derive(Component)]
struct Search;
#[derive(Component)]
struct Hint;
#[derive(Component)]
struct Results;
#[derive(Component, Clone, Copy)]
enum Action {
    Close,
    Minimise,
    Clear,
    Pick(usize),
    Level,
    More,
    Journal,
    Expanded(full::Choice),
}
/// The controls that the player holds down. A repaint replaces them, and a click counts only when
/// its press and its release meet the same control, so the repaint waits for the release.
type Held<'w, 's> = Query<'w, 's, (), (With<Action>, With<bevy::ui::Pressed>)>;
#[derive(Resource, Default)]
pub(in crate::bevy_shell) struct Dock {
    generation: Option<u64>,
    pub(super) minimised: bool,
    level_only: bool,
    index: usize,
    search: String,
    last: Option<std::time::Instant>,
    painted: Option<Card>,
    expanded: Option<full::Browser>,
}
impl Dock {
    pub(in crate::bevy_shell) fn toggle(&mut self, owner: &HostOwner) {
        if self.generation == Some(owner.generation()) {
            self.generation = None;
            return;
        }
        if let Some(play) = &owner.play {
            *self = Self {
                generation: Some(owner.generation()),
                ..default()
            };
            ask_vocation(&play.link);
            let book = play.link.spellbook_state();
            if book.selected && book.pending.is_none() && !book.open {
                play.link.spellbook_request(book.filter, 0);
            }
        }
    }
}
/// Both lists start with the spells of the player's own vocation.
fn ask_vocation(link: &crate::play::PlayLink) {
    let (vocation, pending) = link.own_hud_vocation();
    if vocation.is_none() && !pending {
        link.request_hud_stamina();
    }
}
pub(super) fn install(app: &mut App) {
    app.init_resource::<Dock>()
        .add_systems(Update, (project, full::project).chain())
        .add_observer(activate);
}
fn activate(
    event: On<Activate>,
    actions: Query<&Action>,
    mut dock: ResMut<Dock>,
    mut owner: NonSendMut<HostOwner>,
    mut search: Query<&mut EditableText, With<Search>>,
    guard: ModalGuard,
) {
    let Ok(action) = actions.get(event.entity) else {
        return;
    };
    if owner.modal_active()
        || !guard.allows(event.entity)
        || dock.generation != Some(owner.generation())
    {
        return;
    }
    match action {
        Action::Close => dock.generation = None,
        Action::Minimise => dock.minimised = !dock.minimised,
        Action::Clear => {
            if let Ok(mut text) = search.single_mut() {
                text.editor_mut().set_text("");
            }
        }
        Action::Level => {
            dock.level_only = !dock.level_only;
            dock.index = 0;
        }
        Action::Pick(index) => dock.index = *index,
        Action::More => {
            if let Some(play) = owner.play.as_ref() {
                ask_vocation(&play.link);
                dock.expanded = Some(full::Browser::new(
                    dock.level_only,
                    &dock.search,
                    dock.index,
                ));
            }
        }
        Action::Journal => {
            dock.expanded = None;
            super::open_spells(&mut owner);
        }
        Action::Expanded(choice) => full::choose(&mut dock, *choice),
    }
    dock.last = None;
}
fn container(c: &mut Commands, parent: Entity, node: Node, gray: u8) -> Entity {
    let id = c
        .spawn((node, BackgroundColor(Color::srgb_u8(gray, gray, gray))))
        .id();
    c.entity(parent).add_child(id);
    id
}
fn label(c: &mut Commands, s: &Skins, parent: Entity, text: &str) -> Entity {
    let id = c
        .spawn(source::text(text, source::font(s.font.clone(), false)))
        .id();
    c.entity(parent).add_child(id);
    id
}
fn button(
    c: &mut Commands,
    s: &Skins,
    parent: Entity,
    text: &str,
    action: Action,
    w: f32,
    h: f32,
) -> Entity {
    let id = c
        .spawn(source::button(s.buttons.clone(), w))
        .try_insert((
            action,
            Node {
                width: px(w),
                height: px(h),
                border: px(1.).all(),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .id();
    c.entity(parent).add_child(id);
    let caption = c.spawn(source::button_caption(text, s.font.clone())).id();
    c.entity(id).add_child(caption);
    id
}
fn spawn(c: &mut Commands, s: &Skins, parent: Entity, minimised: bool) {
    let root = container(
        c,
        parent,
        Node {
            width: percent(100.),
            flex_shrink: 0.,
            flex_direction: FlexDirection::Column,
            padding: px(2.).all(),
            border: px(1.).all(),
            overflow: Overflow::clip(),
            ..default()
        },
        65,
    );
    c.entity(root)
        .try_insert((Root, BorderColor::all(Color::srgb_u8(30, 30, 30))));
    let bar = container(
        c,
        root,
        Node {
            width: percent(100.),
            height: px(15.),
            align_items: AlignItems::Center,
            column_gap: px(2.),
            ..default()
        },
        44,
    );
    let badge = super::art::fixed(c, &s.font, "control-spellbook", Vec2::splat(13.));
    c.entity(bar).add_child(badge);
    let title = label(c, s, bar, tr("Spell List"));
    c.entity(title).try_insert(Node {
        flex_grow: 1.,
        overflow: Overflow::clip(),
        ..default()
    });
    button(c, s, bar, "=", Action::Journal, 13., 13.);
    button(
        c,
        s,
        bar,
        if minimised { "+" } else { "-" },
        Action::Minimise,
        13.,
        13.,
    );
    button(c, s, bar, "x", Action::Close, 13., 13.);
    let body = container(
        c,
        root,
        Node {
            width: percent(100.),
            flex_direction: FlexDirection::Column,
            ..default()
        },
        65,
    );
    c.entity(body).try_insert(Body);
    let line = container(
        c,
        body,
        Node {
            width: percent(100.),
            height: px(20.),
            align_items: AlignItems::Center,
            ..default()
        },
        37,
    );
    let mut field = EditableText::new("");
    field.max_characters = Some(64);
    let edit = c
        .spawn((
            Search,
            TextInput,
            field,
            source::font(s.font.clone(), false),
            TextColor(Color::WHITE),
            TextLayout::no_wrap(),
            TextCursorStyle::default(),
            TabIndex(0),
            Node {
                flex_grow: 1.,
                width: px(0.),
                height: px(20.),
                padding: px(2.).all(),
                ..default()
            },
        ))
        .id();
    c.entity(line).add_child(edit);
    button(c, s, line, "x", Action::Clear, 19., 19.);
    let hint = label(c, s, line, tr("Type to search"));
    c.entity(hint).try_insert((
        Hint,
        TextColor(Color::srgb_u8(148, 148, 148)),
        Node {
            position_type: PositionType::Absolute,
            left: px(5.),
            top: px(3.),
            ..default()
        },
    ));
    let results = container(
        c,
        body,
        Node {
            width: percent(100.),
            // Reserve the list, filter, title and nine detail lines during loading.
            min_height: px(LISTED + 18. + 18. + 9. * 14.),
            flex_direction: FlexDirection::Column,
            ..default()
        },
        65,
    );
    c.entity(results).try_insert(Results);
    let bottom = container(
        c,
        body,
        Node {
            width: percent(100.),
            justify_content: JustifyContent::Center,
            padding: px(4.).all(),
            ..default()
        },
        65,
    );
    button(c, s, bottom, tr("Show More"), Action::More, 90., 21.);
}
#[derive(Component)]
struct Body;
/// The height of the list in the dock: four spells.
const LISTED: f32 = 4. * 36.;
/// A line of a spell list: the spell, its name, its words and its picture.
type Entry = (u32, String, String, Option<u8>);
#[derive(Clone, PartialEq, Default)]
struct Card {
    rows: Vec<Entry>,
    title: String,
    fields: Vec<(&'static str, String)>,
    position: usize,
    count: usize,
    level_only: bool,
    actor_level: Option<u32>,
}
fn spell_term(value: &'static str) -> &'static str {
    use oteryn_client_ui::localization::{Language, current};
    if current() != Language::Pl {
        return tr(value);
    }
    match value {
        "Untrained" => "Bez profesji",
        "Knight" => "Rycerz",
        "Elite Knight" => "Elitarny rycerz",
        "Druid" => "Druid",
        "Elder Druid" => "Starszy druid",
        "Sorcerer" => "Czarodziej",
        "Master Sorcerer" => "Mistrz magii",
        "Paladin" => "Paladyn",
        "Royal Paladin" => "Królewski paladyn",
        "Monk" => "Mnich",
        "Exalted Monk" => "Wyniesiony mnich",
        "Utility" => "Użytkowe",
        "Offense" => "Atak",
        "Healing" => "Leczenie",
        "Special" => "Specjalne",
        "Nature bursts" => "Wybuchy natury",
        "Crippling" => "Osłabienie",
        "Focus" => "Skupienie",
        "Heavy beams" => "Silne promienie",
        "Stances" => "Postawy",
        "Finishing strikes" => "Ciosy kończące",
        "Virtues" => "Cnoty",
        _ => tr(value),
    }
}
impl Card {
    fn detail(&mut self, field: &'static str, value: String) {
        if let Some((_, current)) = self.fields.iter_mut().find(|(key, _)| *key == field) {
            *current = value;
        }
    }
}
fn matches_search(name: &str, words: &str, needle: &str) -> bool {
    needle.is_empty()
        || name.to_lowercase().contains(needle)
        || words.to_lowercase().contains(needle)
}
fn level_allowed(level: u32, actor: Option<u32>, enabled: bool) -> bool {
    !enabled || actor.is_none_or(|current| level <= current)
}
fn listed(entry: &SpellCatalogEntry) -> Entry {
    (
        entry.cast_index,
        entry.name.clone(),
        entry.words.clone(),
        crate::spell::catalogue_icon_cell(entry),
    )
}
/// Draws one line of a spell list; the caller makes it a button.
fn entry_row(
    c: &mut Commands,
    s: &Skins,
    assets: &AssetServer,
    list: Entity,
    index: usize,
    (_, name, words, icon): &Entry,
    selected: bool,
) -> Entity {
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
        if index.is_multiple_of(2) { 47 } else { 54 },
    );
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
    row
}
fn card(entry: &SpellCatalogEntry) -> Card {
    let mut row = Card {
        title: entry.name.clone(),
        ..default()
    };
    if !entry.words.is_empty() {
        row.fields.push(("Formula", entry.words.clone()));
    }
    row.fields.push(("Vocation", "—".into()));
    let group = entry
        .cooldown_groups
        .iter()
        .filter_map(|id| SPELLBOOK_GROUPS.get(*id as usize).copied())
        .map(spell_term)
        .collect::<Vec<_>>()
        .join(", ");
    if !group.is_empty() {
        row.fields.push(("Group", group));
    }
    row.fields.push((
        "Type",
        tr(if entry.rune_item.is_some() {
            "Rune"
        } else {
            "Instant"
        })
        .into(),
    ));
    row.fields.push(("Cooldown", "—".into()));
    row.fields.push((
        "Mana / SP",
        format!(
            "{}{} / {}",
            entry.mana,
            if entry.mana_percent { "%" } else { "" },
            entry.soul
        ),
    ));
    row.fields.push(("Min Level", entry.level.to_string()));
    row.fields.push(("Premium", "—".into()));
    row
}
fn paint(c: &mut Commands, s: &Skins, assets: &AssetServer, parent: Entity, shown: &Card) {
    c.entity(parent).despawn_children();
    let list = container(
        c,
        parent,
        Node {
            width: percent(100.),
            height: px(LISTED),
            flex_shrink: 0.,
            flex_direction: FlexDirection::Column,
            overflow: Overflow::scroll_y(),
            ..default()
        },
        36,
    );
    c.entity(list)
        .try_insert((ScrollArea, super::install::RememberScroll("spell-dock", 0)));
    if shown.rows.is_empty() {
        label(c, s, list, &shown.title);
    }
    for (index, entry) in shown.rows.iter().enumerate() {
        let row = entry_row(
            c,
            s,
            assets,
            list,
            index,
            entry,
            index + 1 == shown.position,
        );
        c.entity(row).try_insert((Button, Action::Pick(index)));
    }
    let filters = container(
        c,
        parent,
        Node {
            width: percent(100.),
            height: px(18.),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::SpaceBetween,
            padding: UiRect::horizontal(px(3.)),
            ..default()
        },
        46,
    );
    label(
        c,
        s,
        filters,
        &format!("{} / {}", shown.position, shown.count),
    );
    if let Some(level) = shown.actor_level {
        let caption = format!("{} ≤ {level}", tr("Level"));
        let filter = button(c, s, filters, &caption, Action::Level, 87., 16.);
        if shown.level_only {
            c.entity(filter).try_insert(bevy::ui::Checked);
        }
    }
    if shown.fields.is_empty() {
        return;
    }
    let title = container(
        c,
        parent,
        Node {
            width: percent(100.),
            height: px(20.),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            overflow: Overflow::clip(),
            ..default()
        },
        65,
    );
    label(c, s, title, &shown.title);
    for (index, (key, val)) in shown.fields.iter().enumerate() {
        let tint = if index % 2 == 0 { 56 } else { 62 };
        let line = container(
            c,
            parent,
            Node {
                width: percent(100.),
                min_height: px(if *key == "Vocation" { 28. } else { 14. }),
                flex_shrink: 0.,
                column_gap: px(4.),
                overflow: Overflow::clip(),
                ..default()
            },
            tint,
        );
        let caption = container(
            c,
            line,
            Node {
                width: percent(49.),
                flex_shrink: 0.,
                justify_content: JustifyContent::FlexEnd,
                ..default()
            },
            tint,
        );
        let caption_text = label(c, s, caption, &format!("{}:", tr(key)));
        c.entity(caption_text).try_insert((
            TextLayout::justify(Justify::Right),
            Node {
                width: percent(100.),
                min_width: px(0.),
                ..default()
            },
        ));
        let v = label(c, s, line, val);
        c.entity(v).try_insert((
            TextColor(Color::srgb_u8(233, 233, 233)),
            Node {
                flex_grow: 1.,
                flex_basis: px(0.),
                min_width: px(0.),
                ..default()
            },
            TextLayout::default(),
        ));
    }
}
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn project(
    mut c: Commands,
    owner: NonSend<HostOwner>,
    mut dock: ResMut<Dock>,
    s: Res<Skins>,
    assets: Res<AssetServer>,
    sidebar: Res<Sidebar>,
    roots: Query<Entity, With<Root>>,
    search: Query<(Entity, &EditableText), With<Search>>,
    results: Query<Entity, With<Results>>,
    mut visibility: Query<(&mut Node, Has<Hint>), Or<(With<Hint>, With<Body>)>>,
    mut focus: ResMut<InputFocus>,
    held: Held,
) {
    let active = dock.generation == Some(owner.generation()) && owner.play.is_some();
    let Ok(root) = roots.single() else {
        if active {
            spawn(&mut c, &s, sidebar.right_widgets, false);
        }
        return;
    };
    if !active {
        if search.iter().any(|(id, _)| focus.get() == Some(id)) {
            focus.clear();
        }
        c.entity(root).despawn();
        *dock = default();
        return;
    }
    let Some(play) = &owner.play else { return };
    let (Ok((id, field)), Ok(parent)) = (search.single(), results.single()) else {
        return;
    };
    if dock.minimised && focus.get() == Some(id) {
        focus.clear();
    }
    let needle = field.value().to_string();
    for (mut node, hint) in &mut visibility {
        let visible = if hint {
            needle.is_empty() && focus.get() != Some(id)
        } else {
            !dock.minimised
        };
        let display = if visible {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    if dock.minimised || !held.is_empty() {
        return;
    }
    if dock.search != needle {
        dock.search = needle;
        dock.index = 0;
    } else if dock
        .last
        .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(250))
    {
        return;
    }
    dock.last = Some(std::time::Instant::now());
    let needle = dock.search.trim().to_lowercase();
    let catalogue = play.link.spell_catalog_panel();
    let book = play.link.spellbook_state();
    let mut entries: Vec<_> = catalogue
        .catalog
        .entries()
        .iter()
        .filter(|e| catalogue.selected && matches_search(&e.name, &e.words, &needle))
        .collect();
    if entries.is_empty() {
        let own = play.link.own_hud_vocation().0;
        entries.extend(
            book.visible_entries()
                .filter(|(_, e)| full::learnable(e.vocations, own))
                .map(|(_, e)| &e.spell)
                .filter(|e| matches_search(&e.name, &e.words, &needle)),
        );
    }
    let actor_level = play.link.spellbook_actor_level();
    entries.retain(|entry| level_allowed(entry.level, actor_level, dock.level_only));
    entries.sort_by(|a, b| (a.level, &a.name).cmp(&(b.level, &b.name)));
    dock.index = dock.index.min(entries.len().saturating_sub(1));
    let mut shown = if let Some(entry) = entries.get(dock.index) {
        let mut row = card(entry);
        if let Some((_, details)) = book
            .visible_entries()
            .find(|(_, d)| d.spell.cast_index == entry.cast_index)
        {
            let vocations = (0..11)
                .filter(|i| details.vocations & (1 << i) != 0)
                .map(|i| spell_term(SPELLBOOK_VOCATIONS[i + 1]))
                .collect::<Vec<_>>()
                .join(", ");
            if !vocations.is_empty() {
                row.detail("Vocation", vocations);
            }
            row.detail(
                "Premium",
                tr(if details.premium { "Yes" } else { "No" }).to_string(),
            );
        }
        if let Some(info) = book
            .info
            .get(&entry.cast_index)
            .or_else(|| catalogue.info.get(&entry.cast_index))
        {
            let mut times = vec![format!("{}s", info.cooldown_ms as f64 / 1000.)];
            times.extend(
                info.group_cooldowns_ms
                    .iter()
                    .map(|(_, time)| format!("{}s", *time as f64 / 1000.)),
            );
            row.detail("Cooldown", times.join(" / "));
        }
        row
    } else {
        Card {
            title: tr(if book.pending.is_some() {
                "Loading..."
            } else {
                "No matches"
            })
            .to_string(),
            ..default()
        }
    };
    shown.rows = entries.iter().map(|entry| listed(entry)).collect();
    shown.count = entries.len();
    shown.position = if entries.is_empty() {
        0
    } else {
        dock.index + 1
    };
    shown.actor_level = actor_level;
    shown.level_only = dock.level_only;
    if dock.painted.as_ref() != Some(&shown) {
        paint(&mut c, &s, &assets, parent, &shown);
        dock.painted = Some(shown);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spell_dock_level_filter_uses_confirmed_level() {
        assert!(level_allowed(10, Some(10), true));
        assert!(!level_allowed(11, Some(10), true));
        assert!(level_allowed(11, Some(10), false));
        assert!(level_allowed(11, None, true));
    }
    #[test]
    fn spell_dock_search_matches_names_and_formula() {
        assert!(matches_search("Magic Patch", "Exura Infir", "infir"));
        assert!(matches_search("Magic Patch", "Exura Infir", "magic"));
        assert!(!matches_search("Magic Patch", "Exura Infir", "flame"));
    }
    #[test]
    fn spell_dock_card_preserves_actual_cost_and_level() {
        let spell = SpellCatalogEntry {
            cast_index: 3,
            name: "Patch".into(),
            words: "words".into(),
            level: 7,
            mana: 11,
            mana_percent: true,
            soul: 2,
            learned: true,
            available: true,
            cooldown_groups: vec![2],
            rune_item: None,
            needs_direction: None,
            target_or_direction: None,
        };
        let mut shown = card(&spell);
        let before: Vec<_> = shown.fields.iter().map(|(key, _)| *key).collect();
        for key in ["Vocation", "Cooldown", "Premium"] {
            assert!(before.contains(&key));
            shown.detail(key, "confirmed".into());
        }
        assert_eq!(
            before,
            shown.fields.iter().map(|(key, _)| *key).collect::<Vec<_>>()
        );
        assert!(shown.fields.contains(&("Mana / SP", "11% / 2".into())));
        assert!(shown.fields.contains(&("Min Level", "7".into())));
    }
}
