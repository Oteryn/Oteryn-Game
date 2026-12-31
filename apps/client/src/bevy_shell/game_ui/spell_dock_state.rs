//! What the spell list dock and its expanded view hold between frames.
use crate::bevy_shell::owner::HostOwner;
use bevy::prelude::*;
use oteryn_client_runtime::spell_catalog::spellbook_details::DetailedSpell;
use oteryn_session::spell_catalog::SpellCatalogEntry;
use std::{collections::BTreeMap, time::Instant};
#[derive(Component)]
pub(in crate::bevy_shell) struct Root;

#[derive(Resource, Default)]
pub(in crate::bevy_shell) struct Dock {
    pub(in crate::bevy_shell) generation: Option<u64>,
    pub(in crate::bevy_shell) minimised: bool,
    pub(in crate::bevy_shell) level_only: bool,
    pub(in crate::bevy_shell) index: usize,
    pub(in crate::bevy_shell) search: String,
    pub(in crate::bevy_shell) last: Option<Instant>,
    pub(in crate::bevy_shell) painted: Option<Card>,
    pub(in crate::bevy_shell) expanded: Option<Browser>,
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
pub(in crate::bevy_shell) fn ask_vocation(link: &crate::play::PlayLink) {
    let (vocation, pending) = link.own_hud_vocation();
    if vocation.is_none() && !pending {
        link.request_hud_stamina();
    }
}

/// A line of a spell list: the spell, its name, its words and its picture.
pub(in crate::bevy_shell) type Entry = (u32, String, String, Option<u8>);

#[derive(Clone, PartialEq, Default)]
pub(in crate::bevy_shell) struct Card {
    pub(in crate::bevy_shell) rows: Vec<Entry>,
    pub(in crate::bevy_shell) title: String,
    pub(in crate::bevy_shell) fields: Vec<(&'static str, String)>,
    pub(in crate::bevy_shell) position: usize,
    pub(in crate::bevy_shell) count: usize,
    pub(in crate::bevy_shell) level_only: bool,
    pub(in crate::bevy_shell) actor_level: Option<u32>,
}

pub(in crate::bevy_shell) fn matches_search(name: &str, words: &str, needle: &str) -> bool {
    needle.is_empty()
        || name.to_lowercase().contains(needle)
        || words.to_lowercase().contains(needle)
}

pub(in crate::bevy_shell) fn level_allowed(level: u32, actor: Option<u32>, enabled: bool) -> bool {
    !enabled || actor.is_none_or(|current| level <= current)
}

#[derive(Default, Clone, PartialEq, Eq)]
pub(in crate::bevy_shell) struct Filters {
    pub(in crate::bevy_shell) level: bool,
    pub(in crate::bevy_shell) mine: bool,
    pub(in crate::bevy_shell) available: bool,
    pub(in crate::bevy_shell) family: u8,
    pub(in crate::bevy_shell) premium: Option<bool>,
    pub(in crate::bevy_shell) group: u32,
    pub(in crate::bevy_shell) search: String,
}

pub(in crate::bevy_shell) fn family(vocation: u8) -> u8 {
    if vocation < 2 {
        vocation
    } else {
        vocation & !1
    }
}

impl Filters {
    pub(in crate::bevy_shell) fn accepts(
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
pub(in crate::bevy_shell) struct Snapshot {
    pub(in crate::bevy_shell) entries: Vec<Entry>,
    pub(in crate::bevy_shell) card: Card,
    pub(in crate::bevy_shell) description: String,
    pub(in crate::bevy_shell) filters: Filters,
    pub(in crate::bevy_shell) selected: Option<u32>,
    pub(in crate::bevy_shell) status: String,
    pub(in crate::bevy_shell) level: Option<u32>,
    pub(in crate::bevy_shell) vocation: Option<u8>,
    pub(in crate::bevy_shell) premium_available: bool,
    pub(in crate::bevy_shell) retry: bool,
}

#[derive(Default)]
pub(in crate::bevy_shell) struct Browser {
    pub(in crate::bevy_shell) filters: Filters,
    /// The box of the own vocation is still to be chosen, once that vocation is known.
    pub(in crate::bevy_shell) own_family: bool,
    pub(in crate::bevy_shell) selection: Option<u32>,
    pub(in crate::bevy_shell) start: usize,
    pub(in crate::bevy_shell) last: Option<Instant>,
    pub(in crate::bevy_shell) drawn: Option<Snapshot>,
    pub(in crate::bevy_shell) details: BTreeMap<u32, DetailedSpell>,
    pub(in crate::bevy_shell) next: u16,
    pub(in crate::bevy_shell) waiting: bool,
    pub(in crate::bevy_shell) failed: bool,
    pub(in crate::bevy_shell) reset: bool,
    pub(in crate::bevy_shell) scroll: f32,
}

impl Browser {
    pub(in crate::bevy_shell) fn new(level: bool, search: &str, start: usize) -> Self {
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
