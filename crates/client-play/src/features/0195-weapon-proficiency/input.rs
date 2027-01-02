#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
use super::protocol::receipt::SubmissionStamp;
use super::protocol::receipt::{registered, submission_stamp};
use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    activity_scope::PanelRead,
    mailbox::{Mailbox, lock},
};
use oteryn_client_runtime::raw_feature::FeatureCommand;
#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
use oteryn_client_runtime::raw_feature::GatedCommandResult;
#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
use oteryn_client_runtime::weapon_proficiency::CAPABILITY_WEAPON_PROFICIENCY_V1;
use oteryn_client_ui::weapon_proficiency::{Intent, WeaponProficiencyPanel, request};
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;

/// A proficiency mutation and the device generation at submission.
#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProficiencySubmission {
    pub(in crate::play) command: FeatureCommand,
    pub(in crate::play) stamp: SubmissionStamp,
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl ProficiencySubmission {
    pub(in crate::play) fn queued(
        command: FeatureCommand,
        stamp: Option<SubmissionStamp>,
    ) -> PlayCommand {
        if let Some(stamp) = stamp
            && command.capability == CAPABILITY_WEAPON_PROFICIENCY_V1
            && GatedCommandResult::is_proficiency_mutation(command.kind)
        {
            PlayCommand::ProficiencySubmission(Self { command, stamp })
        } else {
            PlayCommand::Feature(command)
        }
    }
}

impl PlayLink {
    pub fn weapon_proficiency_tick(&self, now: std::time::Instant) {
        let mut mailbox = lock(&self.mailbox);
        if !oteryn_client_ui::weapon_proficiency::tick_due(&mailbox.weapon_proficiency, now) {
            return;
        }
        // Behind a closed window its pages can wait for a gap in the walk.
        if !mailbox.weapon_proficiency.open && !mailbox.take_quiet_read() {
            return;
        }
        let mut prepared = mailbox.weapon_proficiency.clone();
        let command = oteryn_client_ui::weapon_proficiency::tick(&mut prepared, now);
        Self::submit_proficiency(&mut mailbox, &self.commands, prepared, command);
    }

    fn submit_proficiency(
        mailbox: &mut Mailbox,
        commands: &UnboundedSender<PlayCommand>,
        prepared: WeaponProficiencyPanel,
        command: Option<FeatureCommand>,
    ) -> bool {
        let Some(command) = command else {
            mailbox.weapon_proficiency = prepared;
            return false;
        };
        let stamp = submission_stamp();
        registered::register(mailbox, Some(commands), command, prepared, stamp)
    }

    /// Both the advancement icon and the HUD progress bar use this exact weapon identity.
    pub fn weapon_proficiency_open_track(&self, advancement: bool) {
        {
            let mut mailbox = lock(&self.mailbox);
            let p = &mut mailbox.weapon_proficiency;
            if p.pending {
                return;
            }
            let definition = if advancement {
                p.advancements.first().copied()
            } else {
                p.progress_entry().map(|entry| entry.definition)
            };
            let row = definition.and_then(|definition| {
                p.catalogue
                    .as_ref()?
                    .entries
                    .iter()
                    .position(|entry| entry.definition == definition)
            });
            let Some(row) = row else {
                return;
            };
            if !p.select_weapon(row) {
                return;
            }
            let weapon = p.weapon;
            p.advancements.retain(|definition| *definition != weapon);
        }
        self.open_proficiency_state(&mut lock(&self.mailbox));
    }
    #[cfg(bevy_shell)]
    pub fn open_equipped_proficiency(&self, definition: u32) {
        use oteryn_client_runtime::equipment::EquipmentSlot;
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.equipment_selected
            || !mailbox
                .inventory
                .inventory
                .as_ref()
                .is_some_and(|inventory| {
                    inventory.equipment.iter().any(|entry| {
                        matches!(
                            entry.slot,
                            EquipmentSlot::LeftHand | EquipmentSlot::RightHand
                        ) && entry.item.item_definition_ref.get() == definition
                    })
                })
        {
            return;
        }
        self.open_catalogued_proficiency(&mut mailbox, definition);
    }
    /// The item menu opens any weapon the server's catalogue lists, equipped or not.
    #[cfg(bevy_shell)]
    pub fn open_weapon_proficiency(&self, definition: u32) {
        self.open_catalogued_proficiency(&mut lock(&self.mailbox), definition);
    }
    #[cfg(bevy_shell)]
    fn open_catalogued_proficiency(&self, mailbox: &mut Mailbox, definition: u32) {
        let panel = &mut mailbox.weapon_proficiency;
        let row = panel
            .catalogue
            .as_ref()
            .and_then(|page| page.entries.iter().position(|e| e.definition == definition));
        if !panel.selected {
            return;
        }
        let whole = panel
            .catalogue
            .as_ref()
            .is_some_and(|page| u32::try_from(page.entries.len()).ok() == Some(page.total));
        if row.is_none() && !whole && panel.takes_equipped_weapon() {
            // The window opens now and shows the weapon once the list has it.
            panel.weapon = 0;
            panel.asked = Some(definition);
            self.open_proficiency_catalogue(mailbox);
        } else if row.is_some_and(|r| panel.select_equipped_weapon(r)) {
            self.open_proficiency_state(mailbox);
        }
    }
    fn open_proficiency_catalogue(&self, mailbox: &mut Mailbox) {
        let panel = &mut mailbox.weapon_proficiency;
        panel.open = true;
        // Restart the catalogue walk without invalidating an in-flight page reply.
        if !panel.pending {
            panel.catalogue_offset = 0;
        }
        mailbox.request_panel_read(
            PanelRead::Proficiency,
            &self.commands,
            |mailbox, commands| {
                Self::submit_proficiency_intent(mailbox, commands, Intent::Catalogue);
            },
        );
    }
    fn open_proficiency_state(&self, mailbox: &mut Mailbox) {
        mailbox.weapon_proficiency.open = true;
        mailbox.request_panel_read(
            PanelRead::Proficiency,
            &self.commands,
            |mailbox, commands| {
                Self::submit_proficiency_intent(mailbox, commands, Intent::State);
            },
        );
    }

    pub fn weapon_proficiency_select_weapon(&self, row: usize) {
        let mut mailbox = lock(&self.mailbox);
        let mut prepared = mailbox.weapon_proficiency.clone();
        if prepared.select_weapon(row) {
            let command = request(&mut prepared, Intent::State);
            Self::submit_proficiency(&mut mailbox, &self.commands, prepared, command);
        }
    }
    pub fn weapon_proficiency_request(&self, intent: Intent) {
        Self::submit_proficiency_intent(&mut lock(&self.mailbox), &self.commands, intent);
    }

    fn submit_proficiency_intent(
        mailbox: &mut Mailbox,
        commands: &UnboundedSender<PlayCommand>,
        intent: Intent,
    ) {
        let mut prepared = mailbox.weapon_proficiency.clone();
        let command = request(&mut prepared, intent);
        Self::submit_proficiency(mailbox, commands, prepared, command);
    }

    pub fn weapon_proficiency_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::weapon_proficiency::open_key(events) {
            return false;
        }
        let mut mailbox = lock(&self.mailbox);
        mailbox.weapon_proficiency.asked = None;
        self.open_proficiency_catalogue(&mut mailbox);
        true
    }
}

impl PlayLink {
    /// Recheck the displayed model under its owner lock before selecting a perk.
    pub fn weapon_proficiency_action_bound(
        &self,
        expected: &oteryn_client_ui::weapon_proficiency::WeaponProficiencyPanel,
        action: super::view::ProficiencyAction,
    ) -> bool {
        use super::view::ProficiencyAction;
        let mut mailbox = lock(&self.mailbox);
        let p = &mut mailbox.weapon_proficiency;
        if !p.open || p != expected {
            return false;
        }
        if matches!(action, ProficiencyAction::Close) {
            p.open = false;
            return true;
        }
        if !p.selected || p.pending {
            return false;
        }
        let mut prepared = p.clone();
        let p = &mut prepared;
        let intent = match action {
            ProficiencyAction::Close => return false,
            ProficiencyAction::Slot(slot) => {
                if !(1..=2).contains(&slot) {
                    return false;
                }
                p.clear_confirmation = None;
                p.slot = slot;
                p.shaping_choice = 0;
                mailbox.weapon_proficiency = prepared;
                return true;
            }
            ProficiencyAction::Offer(choice) => {
                let valid =
                    current_slot(p).is_some_and(|slot| usize::from(choice) < slot.offers.len());
                if valid {
                    p.shaping_choice = choice;
                    mailbox.weapon_proficiency = prepared;
                }
                return valid;
            }
            ProficiencyAction::Shape(intent @ (Intent::Clear | Intent::CancelClear)) => {
                // Both only open or close the local confirmation; no command is sent yet.
                request(p, intent);
                mailbox.weapon_proficiency = prepared;
                return true;
            }
            ProficiencyAction::Shape(Intent::ConfirmClear) => Intent::ConfirmClear,
            ProficiencyAction::Modify(level) => {
                let Some(perk) = p
                    .weapon_entry()
                    .and_then(|entry| entry.levels.get(level))
                    .and_then(|row| row.selected)
                else {
                    mailbox.weapon_proficiency.feedback =
                        Some(tr!("Apply the selected perk before modifying it"));
                    return false;
                };
                let Ok(level) = u8::try_from(level) else {
                    return false;
                };
                if !committed_revision(p) {
                    mailbox.weapon_proficiency.feedback = prepared.feedback;
                    return false;
                }
                p.level = level;
                p.perk = perk;
                p.clear_perk = false;
                Intent::Modify
            }
            ProficiencyAction::Shape(
                intent @ (Intent::RankUp
                | Intent::OrbRank
                | Intent::ReshapeOffer
                | Intent::ReshapeChoose
                | Intent::DeclineOffer),
            ) => {
                if !committed_revision(p) {
                    mailbox.weapon_proficiency.feedback = prepared.feedback;
                    return false;
                }
                if intent == Intent::ReshapeChoose
                    && current_slot(p)
                        .is_none_or(|slot| usize::from(p.shaping_choice) >= slot.offers.len())
                {
                    mailbox.weapon_proficiency.feedback =
                        Some(tr!("Select one of the server's current reshape offers"));
                    return false;
                }
                intent
            }
            ProficiencyAction::Shape(_) => return false,
            ProficiencyAction::Refresh => {
                p.catalogue_offset = 0;
                // A refused read of the slots is repeated after the catalogue.
                p.state_refresh_needed |= p.state_selected && p.weapon != 0 && p.shaping.is_none();
                Intent::Catalogue
            }
            ProficiencyAction::Weapon(row) => {
                if !p.select_weapon(row) {
                    return false;
                }
                if !p.state_selected {
                    mailbox.weapon_proficiency = prepared;
                    return true;
                }
                Intent::State
            }
            ProficiencyAction::Perk(level, perk) => {
                let Some(entry) = p.weapon_entry() else {
                    return false;
                };
                let Some(data) = entry.levels.get(level) else {
                    return false;
                };
                let (Ok(level_index), Ok(perk_index)) =
                    (u8::try_from(level), u8::try_from(perk.unwrap_or(0)))
                else {
                    return false;
                };
                if entry
                    .thresholds
                    .get(level)
                    .is_none_or(|xp| entry.experience < *xp)
                    || perk.is_some_and(|index| index >= data.perks.len())
                    || data.selected == perk.map(|_| perk_index)
                {
                    return false;
                }
                p.level = level_index;
                p.perk = perk_index;
                p.clear_perk = perk.is_none();
                Intent::SelectPerk
            }
        };
        let command = request(p, intent);
        Self::submit_proficiency(&mut mailbox, &self.commands, prepared, command)
    }
}

/// The committed shaping slot the player selected, as the server last reported it.
fn current_slot(
    p: &oteryn_client_ui::weapon_proficiency::WeaponProficiencyPanel,
) -> Option<&oteryn_client_runtime::weapon_proficiency_state::Slot> {
    p.shaping
        .as_ref()
        .filter(|state| state.definition == p.weapon)?
        .slots
        .get(usize::from(p.slot).checked_sub(1)?)?
        .as_ref()
}

/// Bind a slot change to the committed shaping revision; a stale or missing one refuses it.
fn committed_revision(
    p: &mut oteryn_client_ui::weapon_proficiency::WeaponProficiencyPanel,
) -> bool {
    let Some(revision) = p
        .shaping
        .as_ref()
        .filter(|state| state.definition == p.weapon && state.revision != 0)
        .map(|state| state.revision)
    else {
        p.feedback = Some(tr!(
            "Refresh committed shaping state before changing a slot"
        ));
        return false;
    };
    p.revision = revision;
    true
}
