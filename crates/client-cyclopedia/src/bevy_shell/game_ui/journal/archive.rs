//! The Magical Archives tab of the Cyclopedia (`magicalArchives.otui` and its Lua): the spells by
//! name on the left with their vocation and search, the chosen one on the right. The server's
//! spellbook comes in pages, which the tab joins; without it the character's own catalogue shows.
mod detail;
mod draw;
use super::*;
use crate::{
    bevy_shell::game_ui::parts::{Combo, FillCell, List},
    play::{
        PlayLink,
        feature_0287_actor_spell_catalog::view::{SpellbookFilter, SpellbookState},
    },
};
use bevy::{ecs::system::SystemParam, ui::InteractionDisabled, ui_widgets::ValueChange};
use oteryn_client_runtime::spell_catalog::spellbook_details::{PAGE_SIZE, Page};
use oteryn_client_ui::{
    server_info::Query as InfoQuery,
    spell_catalog::{Panel, VOCATIONS as KEYS, professions},
};
use oteryn_session::spell_catalog::SpellCatalogEntry;

pub use draw::build;

/// The options of OTClient's vocation box. The number is the server's one for the promoted
/// vocation, which knows every spell of the one before it; 0 is any.
const VOCATIONS: [(&str, u8); 6] = [
    ("All Vocations", 0),
    ("Sorcerer", 5),
    ("Druid", 3),
    ("Paladin", 9),
    ("Knight", 7),
    ("Monk", 11),
];
const PREMIUM: [&str; 3] = ["All accounts", "Free spells", "Premium spells"];
/// The longest search the server takes.
const SEARCH: usize = 64;

/// A filter beside the search field.
#[derive(Clone, Copy, Component, Debug, PartialEq, Eq)]
pub enum Control {
    Vocation,
    Premium,
    Group,
    Learned,
    Castable,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Spell {
    entry: SpellCatalogEntry,
    /// The server's vocation bits.
    pub vocations: u16,
    pub premium: Option<bool>,
    pub magic_level: u32,
}

/// What the rows of the character's own catalogue depend on.
#[derive(PartialEq)]
struct Catalogue {
    revision: Option<u64>,
    pub filter: String,
    max_level: Option<u32>,
    group: Option<u32>,
    pub vocation: Option<String>,
    pub learned: bool,
    usable: bool,
}

#[derive(Default)]
pub struct Archive {
    /// Every spell received for the filter, by name.
    pub spells: Vec<Spell>,
    /// The spells of the list, in its order.
    pub shown: Vec<u32>,
    /// How many pages of `confirmed` are joined.
    pages: u16,
    confirmed: Option<(SpellbookFilter, Page)>,
    /// The page asked last; a refused one is not asked again by itself.
    asked: Option<(SpellbookFilter, u16)>,
    /// A filter chosen while another request is on its way.
    wanted: Option<SpellbookFilter>,
    catalogue: Option<Catalogue>,
    /// The list has to draw `shown`.
    stale: bool,
    drawn: Option<Option<detail::Detail>>,
}

impl Archive {
    /// The list of a window that opens. A request of the last window may still be on its way, or
    /// may just have been answered; the filters start anew, so theirs has to be asked for.
    pub fn of(book: &SpellbookState) -> Self {
        let other = match &book.pending {
            Some(query) => *query != book.filter.query(0),
            None => book
                .confirmed_filter
                .as_ref()
                .is_some_and(|filter| *filter != book.filter),
        };
        Self {
            wanted: (book.selected && book.open && other).then(|| book.filter.clone()),
            ..Self::default()
        }
    }

    /// Joins what the server confirmed since the last frame.
    fn take(&mut self, book: &SpellbookState, panel: &Panel) {
        if book.selected {
            self.take_page(book);
            return;
        }
        let key = Catalogue {
            revision: panel.catalog.revision(),
            filter: panel.filter.clone(),
            max_level: panel.max_level,
            group: panel.group,
            vocation: panel.vocation.clone(),
            learned: panel.learned_only,
            usable: panel.selected && !panel.filter_error,
        };
        if self.catalogue.as_ref() == Some(&key) {
            return;
        }
        self.catalogue = Some(key);
        self.spells = panel
            .visible_spells()
            .map(|entry| Spell {
                vocations: professions(entry)
                    .iter()
                    .filter_map(|name| KEYS.iter().position(|key| key == name))
                    .fold(0, |bits, place| bits | (1 << place)),
                entry: entry.clone(),
                premium: None,
                magic_level: 0,
            })
            .collect();
        self.sort();
    }

    fn take_page(&mut self, book: &SpellbookState) {
        let (Some(filter), Some(page)) = (&book.confirmed_filter, &book.page) else {
            return;
        };
        let known = self.confirmed.as_ref();
        if known.is_some_and(|(old, last)| old == filter && last == page) {
            return;
        }
        if page.page == 0 {
            self.spells.clear();
            self.asked = None;
        } else if page.page != self.pages || known.is_none_or(|(old, _)| old != filter) {
            return;
        }
        self.pages = page.page + 1;
        self.spells
            .extend(page.entries.iter().map(|detailed| Spell {
                entry: detailed.spell.clone(),
                vocations: detailed.vocations,
                premium: Some(detailed.premium),
                magic_level: detailed.magic_level,
            }));
        self.confirmed = Some((filter.clone(), page.clone()));
        self.sort();
    }

    fn sort(&mut self) {
        self.spells
            .sort_by_cached_key(|spell| (spell.entry.name.to_lowercase(), spell.entry.cast_index));
        self.stale = true;
    }

    /// Asks for the filter that had to wait, else for the next page of the confirmed one.
    fn ask(&mut self, link: &PlayLink, book: &SpellbookState) {
        if !book.selected || !book.open || book.pending.is_some() {
            return;
        }
        if let Some(filter) = &self.wanted {
            if link.spellbook_request(filter.clone(), 0) {
                self.asked = None;
                self.wanted = None;
            }
            return;
        }
        let (Some(filter), Some(page)) = (&book.confirmed_filter, &book.page) else {
            return;
        };
        if *filter != book.filter {
            return;
        }
        let joined = self
            .confirmed
            .as_ref()
            .is_some_and(|(old, last)| old == filter && last == page);
        // The spell list beside the game may have left a later page here.
        let next = if joined { self.pages } else { 0 };
        if next > 0 && usize::from(next) * PAGE_SIZE >= usize::from(page.total)
            || self
                .asked
                .as_ref()
                .is_some_and(|(old, asked)| old == filter && *asked == next)
        {
            return;
        }
        let sent = if next == 0 {
            link.spellbook_request(filter.clone(), 0)
        } else {
            link.spellbook_page(filter, page.page, page.total, true)
        };
        if sent {
            self.asked = Some((filter.clone(), next));
        }
    }

    pub fn lists(&self, id: u32) -> bool {
        self.shown.contains(&id)
    }

    pub fn status(&self, book: &SpellbookState, panel: &Panel) -> String {
        let text = if book.selected {
            if book.pending.is_some() || self.wanted.is_some() {
                "Loading spells…"
            } else {
                book.feedback.as_str()
            }
        } else if !panel.selected {
            "Spell catalogue unavailable in this session."
        } else if panel.filter_error {
            "Check search and maximum level."
        } else {
            ""
        };
        labels::caption(text).to_owned()
    }
}

/// Brings the list and the details to what the server confirmed; returns the status line.
pub fn project(
    commands: &mut Commands,
    (skin, assets): (&Skins, &AssetServer),
    (link, book, panel): (&PlayLink, &SpellbookState, &Panel),
    state: &mut State,
    widgets: widgets::Widgets,
    lists: &mut Query<&mut List>,
) -> String {
    let archive = &mut state.archive;
    archive.take(book, panel);
    archive.ask(link, book);
    let shown: Vec<u32> = archive
        .spells
        .iter()
        .filter(|spell| !book.selected || !book.learned_only || spell.entry.learned)
        .map(|spell| spell.entry.cast_index)
        .collect();
    if shown != archive.shown {
        archive.shown = shown;
        archive.stale = true;
    }
    let place = state
        .selected_spell
        .and_then(|id| archive.shown.iter().position(|shown| *shown == id));
    if place.is_none() {
        state.selected_spell = None;
    }
    // The list of a window built in this frame is not there yet.
    if archive.stale
        && let Ok(mut list) = lists.get_mut(widgets.rows)
    {
        list.show(archive.shown.len(), place);
        archive.stale = false;
    }
    let info = if book.selected {
        &book.info
    } else {
        &panel.info
    };
    let chosen = state.selected_spell.and_then(|id| {
        archive
            .spells
            .iter()
            .find(|spell| spell.entry.cast_index == id)
            .map(|spell| detail::Detail::of(spell, info.get(&id)))
    });
    if archive.drawn.as_ref() != Some(&chosen) {
        commands.entity(widgets.missions).despawn_children();
        draw::detail(commands, skin, assets, widgets.missions, chosen.as_ref());
        archive.drawn = Some(chosen);
    }
    archive.status(book, panel)
}

/// The place of a server vocation in `VOCATIONS`; a base vocation and its promotion share one.
fn vocation_place(id: u8) -> usize {
    VOCATIONS
        .iter()
        .position(|(_, promoted)| id > 0 && (*promoted == id || *promoted == id + 1))
        .unwrap_or(0)
}

/// The values the filters show.
struct Filters {
    pub vocation: usize,
    pub premium: usize,
    group: usize,
    pub learned: bool,
    castable: bool,
}
impl Filters {
    fn of(book: &SpellbookState, panel: &Panel, archive: &Archive) -> Self {
        if book.selected {
            let filter = archive.wanted.as_ref().unwrap_or(&book.filter);
            return Self {
                vocation: vocation_place(filter.vocation),
                premium: filter.premium.into(),
                group: filter.group.into(),
                learned: book.learned_only,
                castable: filter.max_level > 0,
            };
        }
        let vocation = panel
            .vocation
            .as_ref()
            .and_then(|name| KEYS.iter().position(|key| key == name))
            .and_then(|place| u8::try_from(place + 1).ok());
        Self {
            vocation: vocation.map_or(0, vocation_place),
            premium: 0,
            group: panel
                .group
                .and_then(|group| usize::try_from(group).ok())
                .unwrap_or(0),
            learned: panel.learned_only,
            castable: panel.max_level.is_some(),
        }
    }
    fn place(&self, control: Control) -> usize {
        match control {
            Control::Vocation => self.vocation,
            Control::Premium => self.premium,
            Control::Group => self.group,
            Control::Learned => self.learned.into(),
            Control::Castable => self.castable.into(),
        }
    }
}

/// Shows the filters as they are after "My vocation", a refusal or a choice that had to wait.
pub(super) fn controls(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    mut combos: Query<(&Control, &mut Combo)>,
    checks: Query<(Entity, &Control, Has<Checked>), Without<Combo>>,
    actions: Query<(Entity, &Action, Has<InteractionDisabled>)>,
) {
    let Some(play) = owner.play.as_ref().filter(|_| !combos.is_empty()) else {
        return;
    };
    let filters = Filters::of(
        &play.link.spellbook_state(),
        &play.link.spell_catalog_panel(),
        &state.archive,
    );
    for (control, mut combo) in &mut combos {
        let place = filters.place(*control);
        if combo.selected != place {
            combo.selected = place;
        }
    }
    for (entity, control, checked) in &checks {
        let wanted = filters.place(*control) > 0;
        if wanted && !checked {
            commands.entity(entity).try_insert(Checked);
        } else if !wanted && checked {
            commands.entity(entity).try_remove::<Checked>();
        }
    }
    for (entity, action, disabled) in &actions {
        if !matches!(action.kind, Kind::Cast | Kind::Assign(_)) {
            continue;
        }
        let wanted = state.selected_spell.is_none();
        if wanted && !disabled {
            commands.entity(entity).try_insert(InteractionDisabled);
        } else if !wanted && disabled {
            commands.entity(entity).try_remove::<InteractionDisabled>();
        }
    }
}

/// The player's choice in one of the parts, as an action of the window.
#[derive(SystemParam)]
struct Input<'w, 's> {
    guard: ModalGuard<'w, 's>,
    fields: Query<'w, 's, (Entity, &'static Field, &'static EditableText)>,
    owner: NonSendMut<'w, HostOwner>,
    state: ResMut<'w, State>,
}
impl Input<'_, '_> {
    fn request(&mut self, kind: Kind, source: Entity) {
        if let Some(key) = self.state.key
            && self.guard.allows(source)
        {
            submission::request(
                &mut self.owner,
                &mut self.state,
                Action { key, kind },
                &self.fields,
                source,
            );
        }
    }
}

fn searched(event: On<ValueChange<String>>, mut input: Input) {
    input.request(Kind::Search, event.source);
}

fn picked(event: On<ValueChange<usize>>, controls: Query<&Control>, mut input: Input) {
    let (Ok(control), Ok(place)) = (controls.get(event.source), u8::try_from(event.value)) else {
        return;
    };
    let kind = match control {
        Control::Vocation => Kind::Vocation(VOCATIONS.get(event.value).map_or(0, |found| found.1)),
        Control::Premium => Kind::Premium(place),
        Control::Group => Kind::Group(place),
        Control::Learned | Control::Castable => return,
    };
    input.request(kind, event.source);
}

fn ticked(event: On<ValueChange<bool>>, controls: Query<&Control>, mut input: Input) {
    match controls.get(event.source) {
        Ok(Control::Learned) => input.request(Kind::LearnedOnly, event.source),
        Ok(Control::Castable) => input.request(Kind::Castable, event.source),
        _ => {}
    }
}

fn chosen(event: On<ValueChange<usize>>, mut input: Input) {
    if let Some(id) = input.state.archive.shown.get(event.value).copied() {
        input.request(Kind::Spell(id), event.source);
    }
}

fn fill(event: On<FillCell>, state: Res<State>, skin: Res<Skins>, mut commands: Commands) {
    let spell = state.archive.shown.get(event.index).and_then(|id| {
        state
            .archive
            .spells
            .iter()
            .find(|spell| spell.entry.cast_index == *id)
    });
    if let Some(spell) = spell {
        draw::row(&mut commands, &skin, event.cell, &spell.entry.name);
    }
}

/// Chooses a spell the window lists.
pub(super) fn select(
    link: &PlayLink,
    book: &SpellbookState,
    state: &mut State,
    id: u32,
    listed: bool,
) -> bool {
    if book.selected {
        if !listed {
            return false;
        }
        // The descriptions of an earlier page are dropped when the next page arrives.
        if !book.info.contains_key(&id) {
            link.server_info_request(InfoQuery::Spells(vec![id]));
        }
    } else if !link.spell_catalog_select(id) {
        return false;
    }
    state.selected_spell = Some(id);
    true
}

/// Applies a filter: in the server's spellbook, else in the character's own catalogue.
pub(super) fn filter(
    link: &PlayLink,
    (book, panel): (&SpellbookState, &Panel),
    state: &mut State,
    kind: Kind,
    search: &str,
) -> bool {
    if search.len() > SEARCH || search.chars().any(char::is_control) {
        state.validation_error = Some(ValidationError::SearchTooLong);
        return false;
    }
    let own_vocation = if matches!(kind, Kind::MyVocation) {
        let character = link.cyclopedia_character_panel();
        if !character.selected || !character.extensions.vocation {
            state.validation_error = Some(ValidationError::VocationUnavailable);
            return false;
        }
        let Some(id) = character.own_vocation_id else {
            link.cyclopedia_character_request(
                oteryn_client_ui::cyclopedia_character::Intent::OwnVocation,
            );
            return false;
        };
        id
    } else {
        0
    };
    let level = link.spellbook_actor_level();
    if !book.selected {
        return filter_catalogue(link, panel, state, (kind, own_vocation, level), search);
    }
    if matches!(kind, Kind::LearnedOnly) {
        return link.spellbook_toggle_learned_only();
    }
    let current = state.archive.wanted.as_ref().unwrap_or(&book.filter);
    let mut filter = SpellbookFilter {
        search: search.to_owned(),
        min_level: 0,
        ..current.clone()
    };
    match kind {
        // The live search and Enter may both bring the same text.
        Kind::Search => {
            if filter == *current && book.feedback.is_empty() {
                return true;
            }
        }
        Kind::Castable if filter.max_level > 0 => filter.max_level = 0,
        Kind::Castable => {
            let Some(level) = level else {
                state.validation_error = Some(ValidationError::ActorLevelUnavailable);
                return false;
            };
            filter.max_level = level;
        }
        Kind::MyVocation if filter.vocation == own_vocation => filter.vocation = 0,
        Kind::MyVocation => filter.vocation = own_vocation,
        Kind::Vocation(id) => filter.vocation = id,
        Kind::Premium(premium) => filter.premium = premium,
        Kind::Group(group) => filter.group = group,
        _ => return false,
    }
    if link.spellbook_request(filter.clone(), 0) {
        state.archive.asked = None;
        state.archive.wanted = None;
        return true;
    }
    if book.pending.is_some() {
        state.archive.wanted = Some(filter);
        return true;
    }
    false
}

fn filter_catalogue(
    link: &PlayLink,
    panel: &Panel,
    state: &mut State,
    (kind, own_vocation, level): (Kind, u8, Option<u32>),
    search: &str,
) -> bool {
    let named = |id: u8| {
        id.checked_sub(1)
            .and_then(|place| KEYS.get(usize::from(place)))
            .map(|name| (*name).to_owned())
    };
    let mut vocation = panel.vocation.clone();
    let mut group = panel.group;
    let mut learned = panel.learned_only;
    let mut max_level = panel.max_level;
    match kind {
        Kind::Search => {}
        Kind::MyVocation => {
            let own = named(own_vocation);
            if own.is_none() {
                return false;
            }
            vocation = own.filter(|name| panel.vocation.as_ref() != Some(name));
        }
        Kind::Vocation(id) => vocation = named(id),
        Kind::Group(place) => group = (place > 0).then_some(place.into()),
        Kind::LearnedOnly => learned = !learned,
        Kind::Castable if max_level.is_some() => max_level = None,
        Kind::Castable => {
            if level.is_none() {
                state.validation_error = Some(ValidationError::ActorLevelUnavailable);
                return false;
            }
            max_level = level;
        }
        _ => return false,
    }
    link.spell_catalog_search(
        search,
        &max_level.map(|level| level.to_string()).unwrap_or_default(),
        &group.map(|group| group.to_string()).unwrap_or_default(),
        learned,
        vocation.as_deref().unwrap_or(""),
    )
}

/// The names of the list and the details of one spell as text, for tests without a window.
#[cfg(any(test, feature = "test-support"))]
pub fn read(book: &SpellbookState, panel: &Panel, id: u32) -> (Vec<String>, String) {
    let mut archive = Archive::default();
    archive.take(book, panel);
    let info = if book.selected {
        &book.info
    } else {
        &panel.info
    };
    let names = archive.spells.iter().map(|spell| spell.entry.name.clone());
    let detail = archive
        .spells
        .iter()
        .find(|spell| spell.entry.cast_index == id)
        .map(|spell| detail::Detail::of(spell, info.get(&id)).text())
        .unwrap_or_default();
    (names.collect(), detail)
}
