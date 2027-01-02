//! World and channel navigation within the same account selection request.
use super::*;
use crate::character_selection::CharacterRow;
use std::collections::BTreeSet;

#[derive(Component, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    #[default]
    Worlds,
    Channels,
    Characters,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Entry {
    World(usize),
    Channel(usize, usize),
    DefaultChannel,
}

#[derive(Default)]
pub(super) struct Route {
    pub stage: Stage,
    pub worlds: Vec<Entry>,
    pub channels: Vec<Entry>,
    pub world_row: Option<usize>,
    pub(super) channel: Option<String>,
    pub channel_cursor: usize,
    pub world_cursor: usize,
    pub last_click: Option<(Entry, std::time::Instant)>,
    /// The World and Channel were chosen before sign-in, so the roster holds no other.
    pub fixed: bool,
}

impl Route {
    pub fn cursor(&self) -> usize {
        if self.stage == Stage::Worlds {
            self.world_cursor
        } else {
            self.channel_cursor
        }
    }
}

impl PickerState {
    pub(super) fn worlds(&mut self, rows: &[CharacterRow]) {
        let mut seen = BTreeSet::new();
        let ids: Vec<_> = (0..rows.len())
            .filter(|&i| rows[i].available && seen.insert(&rows[i].character.world_id))
            .collect();
        self.route.worlds = ids.iter().copied().map(Entry::World).collect();
        let preferred = self
            .selected
            .and_then(|i| rows.get(i))
            .map(|r| &r.character.world_id);
        let cursor = ids
            .iter()
            .position(|&i| Some(&rows[i].character.world_id) == preferred)
            .unwrap_or_default();
        if let Some(&entry) = self.route.worlds.get(cursor) {
            self.choose(entry, rows);
        }
    }

    pub(super) fn choose(&mut self, entry: Entry, rows: &[CharacterRow]) {
        match entry {
            Entry::World(i) => {
                let Some(pos) = self.route.worlds.iter().position(|&e| e == entry) else {
                    return;
                };
                if self.route.world_row != Some(i) {
                    self.route.world_row = Some(i);
                    self.route.last_click = None;
                    self.route.channels = vec![Entry::DefaultChannel];
                    let mut seen = BTreeSet::new();
                    for (r, row) in rows.iter().enumerate().filter(|(_, r)| {
                        r.available && r.character.world_id == rows[i].character.world_id
                    }) {
                        for (c, ch) in row.channels.iter().enumerate() {
                            if seen.insert(&ch.id) {
                                self.route.channels.push(Entry::Channel(r, c));
                            }
                        }
                    }
                    self.route.channel = None;
                    self.route.channel_cursor = 0;
                }
                self.route.stage = Stage::Worlds;
                self.route.world_cursor = pos;
            }
            Entry::DefaultChannel | Entry::Channel(_, _) => {
                let Some(pos) = self.route.channels.iter().position(|&e| e == entry) else {
                    return;
                };
                self.route.channel_cursor = pos;
                self.route.channel = match entry {
                    Entry::Channel(i, j) => Some(rows[i].channels[j].id.clone()),
                    _ => None,
                };
                self.route.stage = Stage::Channels;
            }
        }
        self.reveal_selection = true;
        self.last_click = None;
    }

    pub(super) fn browse(&mut self, forward: bool, rows: &[CharacterRow]) {
        let entries = if self.route.stage == Stage::Worlds {
            &self.route.worlds
        } else {
            &self.route.channels
        };
        let index = self.route.cursor();
        let mut cursor = index;
        while let Some(next) = if forward {
            cursor.checked_add(1)
        } else {
            cursor.checked_sub(1)
        } {
            let Some(&entry) = entries.get(next) else {
                break;
            };
            cursor = next;
            if let Entry::Channel(i, j) = entry
                && let Some(request) = self.request
                && realm_view::blocked(request, Some(&rows[i].channels[j].id))
            {
                continue;
            }
            self.choose(entry, rows);
            break;
        }
    }

    pub(super) fn back(&mut self, _rows: &[CharacterRow]) -> bool {
        if self.route.stage != Stage::Characters {
            return false;
        }
        let welcome = std::mem::take(&mut self.welcome);
        if self.route.fixed {
            self.reveal_selection = true;
            return welcome;
        }
        self.route.stage = Stage::Channels;
        self.route.last_click = None;
        self.list = None;
        self.last_click = None;
        self.reveal_selection = true;
        true
    }

    /// Lists the characters of the chosen world and channel in roster order.
    pub(super) fn list_rows(&mut self, rows: &[CharacterRow]) {
        let Some(world) = self.route.world_row else {
            return;
        };
        let world_id = &rows[world].character.world_id;
        self.order = self
            .sorted
            .iter()
            .copied()
            .filter(|&i| {
                let row = &rows[i];
                row.character.world_id == *world_id
                    && self
                        .route
                        .channel
                        .as_ref()
                        .is_none_or(|id| row.channels.iter().any(|c| &c.id == id))
            })
            .collect();
    }

    pub(super) fn proceed(&mut self, rows: &[CharacterRow]) {
        if self.route.world_row.is_none() {
            return;
        }
        self.list_rows(rows);
        let selected = self
            .selected
            .filter(|i| self.order.contains(i) && rows[*i].available)
            .or_else(|| self.order.iter().copied().find(|&i| rows[i].available));
        self.selected = None;
        self.channel = None;
        if let Some(i) = selected {
            self.select_row(i, rows);
        }
        self.route.stage = Stage::Characters;
        self.route.last_click = None;
        self.list = None;
        self.last_click = None;
        self.reveal_selection = true;
    }

    pub(super) fn select_row(&mut self, index: usize, rows: &[CharacterRow]) {
        if self.order.contains(&index) && rows[index].available {
            self.selected = Some(index);
            self.channel = rows[index]
                .channels
                .iter()
                .position(|channel| self.route.channel.as_ref() == Some(&channel.id));
        }
    }
}

#[derive(Component)]
pub(in crate::bevy_shell) struct PingCell {
    pub request: u64,
    pub row: usize,
    pub channel: usize,
    pub displayed: Option<u32>,
}

pub(super) fn ping_text(ms: Option<u32>) -> String {
    ms.map_or_else(|| "—".into(), |ms| format!("{ms} ms"))
}
