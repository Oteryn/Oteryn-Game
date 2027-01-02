//! One player action of the Wheel window is one call here: the choice, its checks and its
//! command share one lock, so an answer of the server cannot fall between them.
use super::super::view::presets::{Load, submit_named};
use super::shared::{Change, adjust, editable};
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::wheel_allocation::{Intent, WheelPanel, gems, reshape_position};
use std::sync::MutexGuard;

/// The points of a new preset: none, those of a saved preset, or a build code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NewPreset {
    Empty,
    Copy(String),
    Code(String),
}

/// Nothing of the Atelier is under way that a further change would disturb.
fn idle(panel: &WheelPanel) -> bool {
    panel.ready() && panel.gems.pending.is_none() && panel.gems.review.is_none()
}

impl PlayLink {
    fn wheel_act(&self, act: impl FnOnce(&mut Mailbox) -> bool) -> bool {
        let mut m = lock(&self.mailbox);
        if !m.shared_frontend
            || m.wheel_shutdown
            || self.commands.is_closed()
            || !m.wheel.open
            || m.world_input_blocked()
            || m.server_modal.is_active()
        {
            return false;
        }
        act(&mut m)
    }

    /// Adds or removes points of a slice in the draft.
    pub fn wheel_points(&self, slot: usize, change: Change) -> bool {
        self.wheel_act(|m| adjust(&mut m.wheel, slot, change))
    }

    /// The right button on a slice: fills it by `amount`, or as far as the points go, and
    /// empties a slice that takes no more.
    pub fn wheel_slice_click(&self, slot: usize, amount: Option<u16>) -> bool {
        self.wheel_act(|m| {
            adjust(&mut m.wheel, slot, amount.map_or(Change::Fill, Change::Add))
                || adjust(&mut m.wheel, slot, Change::Empty)
        })
    }

    /// Reveals a gem of this quality at once.
    pub fn wheel_reveal(&self, quality: u8) -> bool {
        self.wheel_act(|m| {
            if !idle(&m.wheel) || quality > 2 {
                return false;
            }
            m.wheel.quality = quality;
            self.at_once(m, Intent::Reveal)
        })
    }

    /// Raises this modifier to `grade` at once, if that is still its next grade.
    pub fn wheel_enhance(&self, (kind, id): (u8, u16), grade: u8) -> bool {
        self.wheel_act(|m| {
            if !idle(&m.wheel) || m.wheel.grade(kind, id) + 1 != grade {
                return false;
            }
            if !m.wheel.modifiers().contains(&(kind, id)) {
                // An older server lists only the modifiers of the chosen gem.
                let holder = m.wheel.confirmed_atelier.as_ref().and_then(|atelier| {
                    atelier
                        .gems
                        .iter()
                        .find(|gem| {
                            gem.modifiers
                                .iter()
                                .enumerate()
                                .any(|(index, held)| (u8::from(index == 2), *held) == (kind, id))
                        })
                        .map(|gem| gem.id)
                });
                m.wheel.select_gem(holder);
            }
            m.wheel.modifier = Some((kind, id));
            self.at_once(m, Intent::GradeUp)
        })
    }

    /// Stages the operation and sends it: the button the player pressed shows its price.
    fn at_once(&self, m: &mut Mailbox, intent: Intent) -> bool {
        super::enqueue(m, &self.commands, intent);
        if m.wheel.gems.review.is_none() {
            return false;
        }
        super::gem_presentation::confirm(m, &self.commands);
        m.wheel.pending.is_some()
    }

    fn choose(m: &mut Mailbox, gem: [u8; 16]) -> bool {
        let known = idle(&m.wheel)
            && m.wheel
                .confirmed_atelier
                .as_ref()
                .is_some_and(|atelier| atelier.gems.iter().any(|known| known.id == gem));
        if known {
            m.wheel.select_gem(Some(gem));
        }
        known
    }

    pub fn wheel_lock_gem(&self, gem: [u8; 16], locked: bool) -> bool {
        self.wheel_act(|m| {
            if !Self::choose(m, gem) || m.wheel.selected_gem().is_none_or(|g| g.locked == locked) {
                return false;
            }
            super::enqueue(m, &self.commands, Intent::ToggleLock);
            m.wheel.pending.is_some()
        })
    }

    /// Puts the gem into the vessel, or empties the vessel.
    pub fn wheel_vessel(&self, slot: u8, gem: Option<[u8; 16]>) -> bool {
        self.wheel_act(|m| {
            if !idle(&m.wheel) || slot >= m.wheel.vessel_slot_count() {
                return false;
            }
            if let Some(gem) = gem
                && !Self::choose(m, gem)
            {
                return false;
            }
            m.wheel.vessel_slot = slot;
            if !m.wheel.atelier_v2 {
                return if gem.is_some() {
                    m.wheel.socket_selected()
                } else {
                    m.wheel.clear_vessel()
                };
            }
            let intent = if gem.is_some() {
                Intent::ReplaceVessel
            } else {
                Intent::ClearVessel
            };
            super::enqueue(m, &self.commands, intent);
            m.wheel.pending.is_some()
        })
    }

    /// Prepares the destruction of a gem; it waits for `wheel_answer`.
    pub fn wheel_destroy(&self, gem: [u8; 16]) -> bool {
        self.wheel_act(|m| {
            if !Self::choose(m, gem) {
                return false;
            }
            super::enqueue(m, &self.commands, Intent::Dismantle);
            m.wheel.gems.review.is_some()
        })
    }

    /// Prepares the reshape of one modifier of a gem. The requirements may be read again first;
    /// the operation then waits for `wheel_answer`.
    pub fn wheel_reshape(&self, gem: [u8; 16], modifier: (u8, u16)) -> bool {
        self.wheel_act(|m| {
            if !Self::choose(m, gem) {
                return false;
            }
            m.wheel.modifier = Some(modifier);
            if m.wheel
                .selected_gem()
                .and_then(|gem| reshape_position(&m.wheel, gem))
                .is_none()
            {
                return false;
            }
            super::enqueue(m, &self.commands, Intent::Reshape);
            m.wheel.gems.review.is_some() || m.wheel.pending.is_some()
        })
    }

    /// The player's Yes or No to the prepared operation.
    pub fn wheel_answer(&self, yes: bool) -> bool {
        self.wheel_act(|m| {
            if m.wheel.gems.review.is_none() {
                return false;
            }
            if yes {
                super::gem_presentation::confirm(m, &self.commands);
                m.wheel.pending.is_some()
            } else {
                m.wheel.gems.review = None;
                gems::reshape_after_refresh(&mut m.wheel, None);
                true
            }
        })
    }

    /// Whether a preset is on its way to the file.
    pub fn wheel_presets_saving(&self) -> bool {
        lock(&self.mailbox).wheel_preset_writes.is_some()
    }

    /// Saves a new preset and, once it is in the file, loads its points into the draft.
    pub fn wheel_new_preset(&self, name: &str, source: &NewPreset) -> bool {
        let name = name.trim().to_owned();
        let mut m = lock(&self.mailbox);
        if !m.shared_frontend
            || m.wheel_shutdown
            || self.commands.is_closed()
            || !m.wheel.open
            || m.world_input_blocked()
            || m.server_modal.is_active()
            || !editable(&m.wheel)
            || m.wheel.preset_book.0.contains_key(&name)
        {
            return false;
        }
        let code = match source {
            NewPreset::Empty => {
                let mut empty = m.wheel.clone();
                empty.points = [0; 36];
                Ok(empty.build_code())
            }
            NewPreset::Copy(from) => m
                .wheel
                .preset_book
                .named_code(from)
                .ok_or(tr!("Select a saved preset name")),
            NewPreset::Code(code) => super::super::view::presets::points_code(&m.wheel, code),
        };
        let loadable = code.and_then(|code| m.wheel.clone().load_named_build(&code).map(|()| code));
        match loadable {
            Ok(code) => self.save_then_load(m, 8, [name.clone(), code.clone()], (name, code)),
            Err(reason) => {
                m.wheel.preset_feedback = reason.into();
                false
            }
        }
    }

    /// Writes the preset `written` and loads the other one, a name and a code, after that.
    fn save_then_load(
        &self,
        m: MutexGuard<'_, Mailbox>,
        action: usize,
        written: [String; 2],
        (name, code): (String, String),
    ) -> bool {
        let load = Load {
            name,
            code,
            written,
            draft: m.wheel.points,
        };
        submit_named(&self.mailbox, m, action, String::new(), Some(load))
    }

    /// Whether the text is a build code this Wheel can take.
    pub fn wheel_code_valid(&self, code: &str) -> bool {
        super::super::view::presets::points_code(&lock(&self.mailbox).wheel, code).is_ok()
    }

    /// Whether the code was made for a character of another vocation.
    pub fn wheel_code_of_other_vocation(&self, code: &str) -> bool {
        super::super::view::presets::other_vocation(&lock(&self.mailbox).wheel, code)
    }

    /// Loads a preset into the draft, after saving the draft into the preset `save`.
    pub fn wheel_switch_preset(&self, name: &str, save: Option<String>) -> bool {
        let mut m = lock(&self.mailbox);
        if !m.shared_frontend
            || m.wheel_shutdown
            || self.commands.is_closed()
            || !m.wheel.open
            || m.world_input_blocked()
            || m.server_modal.is_active()
            || !editable(&m.wheel)
        {
            return false;
        }
        let Some(code) = m.wheel.preset_book.named_code(name) else {
            return false;
        };
        let draft = m.wheel.named_build_code();
        if let Some(save) = &save
            && m.wheel.clone().load_named_build(&code).is_ok()
        {
            let load = (name.to_owned(), code);
            return self.save_then_load(m, 9, [save.clone(), draft], load);
        }
        let loaded = m.wheel.load_named_build(&code);
        match loaded {
            Ok(()) => {
                m.wheel.diagram.reset_requested = false;
                m.wheel.feedback = None;
                m.wheel.preset_feedback.clear();
            }
            // The draft stays, and the player can rename, replace or delete the preset.
            Err(reason) => {
                m.wheel.preset_vessels = None;
                m.wheel.preset_feedback = reason.into();
            }
        }
        if let Some(save) = save {
            m.wheel.preset_fields = [save, draft];
            submit_named(&self.mailbox, m, 9, String::new(), None);
            // The write keeps its own copy of the fields.
            m = lock(&self.mailbox);
        }
        m.wheel.preset_fields[0] = name.to_owned();
        loaded.is_ok()
    }
}
