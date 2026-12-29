//! Nine independently docked rows; layout edits are local and never predict a cast.
#[cfg(bevy_shell)]
use super::assignments::BarActions;
#[cfg(bevy_shell)]
use crate::play::feature_0287_actor_spell_catalog::view::ArchiveBindings;
use crate::play::{
    PlayLink, SettingsState,
    mailbox::{Mailbox, lock},
};
use serde::{Deserialize, Serialize};

pub const ROW_SLOTS: usize = 50;
fn default_count() -> u8 {
    50
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BarDock {
    Bottom,
    Left,
    Right,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RowLayout {
    pub dock: BarDock,
    pub enabled: bool,
    pub locked: bool,
    pub offset: u8,
    #[serde(default = "default_count")]
    pub count: u8,
}
impl RowLayout {
    pub fn visible_slots(&self, capacity: usize) -> std::ops::Range<usize> {
        let count = capacity.min(usize::from(self.count));
        let offset = usize::from(self.offset).min(usize::from(self.count) - count);
        offset..offset + count
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BarLayout {
    #[serde(deserialize_with = "read_rows")]
    pub rows: [RowLayout; 9],
}
impl Default for BarLayout {
    fn default() -> Self {
        let mut layout = Self {
            rows: [
                BarDock::Bottom,
                BarDock::Left,
                BarDock::Right,
                BarDock::Bottom,
                BarDock::Bottom,
                BarDock::Left,
                BarDock::Left,
                BarDock::Right,
                BarDock::Right,
            ]
            .map(|dock| RowLayout {
                dock,
                enabled: false,
                locked: false,
                offset: 0,
                count: default_count(),
            }),
        };
        layout.rows[0].enabled = true;
        layout
    }
}
fn read_rows<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<[RowLayout; 9], D::Error> {
    let rows = Vec::<RowLayout>::deserialize(deserializer)?;
    if !matches!(rows.len(), 3 | 9) {
        return Err(serde::de::Error::custom(
            "expected three legacy or nine action bars",
        ));
    }
    let mut result = BarLayout::default().rows;
    for (target, row) in result.iter_mut().zip(rows) {
        *target = row;
    }
    Ok(result)
}
impl BarLayout {
    pub fn valid(&self) -> bool {
        self.rows
            .iter()
            .all(|row| (1..=50).contains(&row.count) && row.offset < row.count)
    }
}
#[derive(Clone, Copy, Debug)]
pub enum BarGesture {
    Configure {
        bar: usize,
        dock: BarDock,
        enabled: bool,
        locked: bool,
    },
    Aim {
        slot: usize,
        aim: super::SpellAim,
    },
    AssignMultiaction {
        slot: usize,
    },
    Count {
        bar: usize,
        count: u8,
    },
    Scroll {
        bar: usize,
        by: i8,
    },
    Swap {
        from: usize,
        to: usize,
    },
    Cast {
        slot: usize,
    },
}
fn visible_layout(mailbox: &Mailbox) -> BarLayout {
    let mut layout = mailbox.bar_actions.layout.clone();
    for (index, row) in layout.rows.iter_mut().enumerate() {
        row.enabled = mailbox
            .local_preferences
            .action_bar
            .row_enabled(index, row.enabled);
    }
    layout
}

impl PlayLink {
    pub fn bar_layout(&self) -> BarLayout {
        visible_layout(&lock(&self.mailbox))
    }
    /// Read the action bar and its persisted spell identities under one mailbox lock.
    #[cfg(bevy_shell)]
    pub(crate) fn read_action_bar<R>(
        &self,
        read: impl FnOnce(
            &BarLayout,
            &BarActions,
            &oteryn_client_runtime::spell::ActionBar,
            &ArchiveBindings,
        ) -> R,
    ) -> R {
        let mailbox = lock(&self.mailbox);
        read(
            &visible_layout(&mailbox),
            &mailbox.bar_actions.saved,
            &mailbox.spell_bar.bar,
            &mailbox.spellbook_details.archive,
        )
    }

    pub fn bar_gesture(&self, gesture: BarGesture) -> bool {
        if let BarGesture::Cast { slot } = gesture {
            let allowed = {
                let mailbox = lock(&self.mailbox);
                let index = slot / ROW_SLOTS;
                mailbox
                    .bar_actions
                    .layout
                    .rows
                    .get(index)
                    .is_some_and(|row| {
                        mailbox
                            .local_preferences
                            .action_bar
                            .row_enabled(index, row.enabled)
                            && slot % ROW_SLOTS < usize::from(row.count)
                    })
            };
            if !allowed {
                return false;
            }
            if let Some(slot) = u32::try_from(slot + 1)
                .ok()
                .and_then(std::num::NonZeroU32::new)
            {
                self.cast_spell_slot(slot);
                return true;
            }
            return false;
        }
        if let BarGesture::AssignMultiaction { slot } = gesture {
            if slot >= oteryn_client_runtime::spell::ACTION_BAR_SLOTS {
                return false;
            }
            return true;
        }
        let mut mailbox = lock(&self.mailbox);
        if let BarGesture::Aim { slot, aim } = gesture {
            if slot >= oteryn_client_runtime::spell::ACTION_BAR_SLOTS {
                return false;
            }
            let action = match mailbox.bar_actions.saved.0.get(&slot) {
                Some(super::BarAction::Spell { name, words, .. }) => super::BarAction::Spell {
                    name: name.clone(),
                    words: words.clone(),
                    aim,
                },
                Some(_) => return false,
                None => {
                    let Some(index) = u32::try_from(slot + 1)
                        .ok()
                        .and_then(std::num::NonZeroU32::new)
                        .and_then(|slot| mailbox.spell_bar.bar.spell(slot))
                    else {
                        return false;
                    };
                    let Some(entry) = mailbox
                        .spell_catalog
                        .catalog
                        .entries()
                        .iter()
                        .find(|entry| entry.cast_index == index.get())
                    else {
                        return false;
                    };
                    super::BarAction::Spell {
                        name: entry.name.clone(),
                        words: entry.words.clone(),
                        aim,
                    }
                }
            };
            return super::assignments::set_action(&mut mailbox, slot, action);
        }
        let preferences = mailbox.local_preferences.action_bar;
        match gesture {
            BarGesture::Configure {
                bar,
                dock,
                enabled,
                locked,
            } => {
                let Some(row) = mailbox.bar_actions.layout.rows.get_mut(bar) else {
                    return false;
                };
                // A lock change can echo the projected visibility. Persist only an actual
                // visibility edit so the three-row view cannot overwrite the saved choice.
                let visibility_changed = enabled != preferences.row_enabled(bar, row.enabled);
                if visibility_changed {
                    row.enabled = enabled;
                }
                row.dock = dock;
                row.locked = locked;
                if visibility_changed {
                    mailbox.local_preferences.action_bar.clear_row_override(bar);
                }
            }
            BarGesture::Count { bar, count } => {
                if !(1..=50).contains(&count) {
                    return false;
                }
                let Some(row) = mailbox.bar_actions.layout.rows.get_mut(bar) else {
                    return false;
                };
                row.count = count;
                row.offset = row.offset.min(count - 1);
            }
            BarGesture::Scroll { bar, by } => {
                let Some(row) = mailbox.bar_actions.layout.rows.get_mut(bar) else {
                    return false;
                };
                row.offset = row.offset.saturating_add_signed(by).min(row.count - 1);
            }
            BarGesture::Swap { from, to } => {
                if [from, to].iter().any(|slot| {
                    let index = slot / ROW_SLOTS;
                    mailbox
                        .bar_actions
                        .layout
                        .rows
                        .get(index)
                        .is_none_or(|row| {
                            !preferences.row_enabled(index, row.enabled)
                                || row.locked
                                || slot % ROW_SLOTS >= usize::from(row.count)
                        })
                }) {
                    return false;
                }
                for slot in [from, to] {
                    crate::play::feature_0287_actor_spell_catalog::view::manage_archive_slot(
                        &mut mailbox,
                        slot,
                    );
                }
                mailbox.spellbook_details.archive.slots.swap(from, to);
                mailbox.spellbook_details.archive_edit =
                    crate::play::feature_0017_attack::view::next_edit();
                mailbox.spell_bar.bar.swap(from, to);
                let first = mailbox.bar_actions.saved.0.remove(&from);
                let second = mailbox.bar_actions.saved.0.remove(&to);
                if let Some(action) = first {
                    mailbox.bar_actions.saved.0.insert(to, action);
                }
                if let Some(action) = second {
                    mailbox.bar_actions.saved.0.insert(from, action);
                }
            }
            BarGesture::Cast { .. }
            | BarGesture::AssignMultiaction { .. }
            | BarGesture::Aim { .. } => return false,
        }
        mailbox.bar_actions.edited();
        true
    }
}

impl SettingsState {
    pub fn sync_bar_actions(&mut self, link: &PlayLink) {
        let mut mailbox = lock(&link.mailbox);
        let live_preferences = mailbox.local_preferences.action_bar;
        let state = &mut mailbox.bar_actions;
        state.reserved = super::hotkeys::reservations(&self.preferences);
        if state.dirty && state.edit > self.bar_actions_edit {
            let edit = state.edit;
            let mut preferences = self.preferences.clone();
            preferences.bar_actions = state.saved.clone();
            preferences.bar_layout = state.layout.clone();
            if live_preferences.three_rows && preferences.action_bar.three_rows {
                for (saved, live) in preferences
                    .action_bar
                    .three_row_overrides_cleared
                    .iter_mut()
                    .zip(live_preferences.three_row_overrides_cleared)
                {
                    *saved |= live;
                }
            }
            preferences.action_keys = state.keys.clone();
            state.dirty = false;
            drop(mailbox);
            self.apply(preferences);
            self.bar_actions_edit = edit;
        } else {
            state.dirty = false;
            state.saved.clone_from(&self.preferences.bar_actions);
            state.layout.clone_from(&self.preferences.bar_layout);
            state.keys.clone_from(&self.preferences.action_keys);
        }
    }
}
