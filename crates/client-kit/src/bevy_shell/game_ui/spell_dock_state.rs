//! What the spell list dock and its expanded view hold between frames.
use crate::bevy_shell::owner::HostOwner;
use bevy::prelude::*;
use oteryn_client_runtime::spell_catalog::spellbook_details::DetailedSpell;
use oteryn_session::spell_catalog::SpellCatalogEntry;
use std::{collections::BTreeMap, time::Instant};
#[derive(Component)]
pub struct Root;

#[derive(Resource, Default)]
pub struct Dock {
    pub generation: Option<u64>,
    pub minimised: bool,
    pub level_only: bool,
    pub index: usize,
    pub search: String,
    pub last: Option<Instant>,
    pub painted: Option<Card>,
    pub expanded: Option<Browser>,
}

impl Dock {
    pub fn toggle(&mut self, owner: &HostOwner) {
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
pub fn ask_vocation(link: &crate::play::PlayLink) {
    let (vocation, pending) = link.own_hud_vocation();
    if vocation.is_none() && !pending {
        link.request_hud_stamina();
    }
}

/// A line of a spell list: the spell, its name, its words and its picture.
pub type Entry = (u32, String, String, Option<u8>);

#[derive(Clone, PartialEq, Default)]
pub struct Card {
    pub rows: Vec<Entry>,
    pub title: String,
    pub fields: Vec<(&'static str, String)>,
    pub position: usize,
    pub count: usize,
    pub level_only: bool,
    pub actor_level: Option<u32>,
}

impl Card {
    pub fn detail(&mut self, field: &'static str, value: String) {
        if let Some((_, current)) = self.fields.iter_mut().find(|(key, _)| *key == field) {
            *current = value;
        }
    }
}

pub fn matches_search(name: &str, words: &str, needle: &str) -> bool {
    needle.is_empty()
        || name.to_lowercase().contains(needle)
        || words.to_lowercase().contains(needle)
}

pub fn level_allowed(level: u32, actor: Option<u32>, enabled: bool) -> bool {
    !enabled || actor.is_none_or(|current| level <= current)
}

#[derive(Default, Clone, PartialEq, Eq)]
pub struct Filters {
    pub level: bool,
    pub mine: bool,
    pub available: bool,
    pub family: u8,
    pub premium: Option<bool>,
    pub group: u32,
    pub search: String,
}

pub fn family(vocation: u8) -> u8 {
    if vocation < 2 {
        vocation
    } else {
        vocation & !1
    }
}

impl Filters {
    pub fn accepts(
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
pub struct Snapshot {
    pub entries: Vec<Entry>,
    pub card: Card,
    pub description: String,
    pub filters: Filters,
    pub selected: Option<u32>,
    pub status: String,
    pub level: Option<u32>,
    pub vocation: Option<u8>,
    pub premium_available: bool,
    pub retry: bool,
}

#[derive(Default)]
pub struct Browser {
    pub filters: Filters,
    /// The box of the own vocation is still to be chosen, once that vocation is known.
    pub own_family: bool,
    pub selection: Option<u32>,
    pub start: usize,
    pub last: Option<Instant>,
    /// When a held arrow key moves the choice again.
    pub arrow: Option<Instant>,
    pub drawn: Option<Snapshot>,
    pub details: BTreeMap<u32, DetailedSpell>,
    pub next: u16,
    pub waiting: bool,
    pub failed: bool,
    pub reset: bool,
    pub scroll: f32,
}

impl Browser {
    pub fn new(level: bool, search: &str, start: usize) -> Self {
        Self {
            filters: Filters {
                level,
                search: search.trim().to_lowercase(),
                ..default()
            },
            own_family: true,
            start,
            ..default()
        }
    }
}
