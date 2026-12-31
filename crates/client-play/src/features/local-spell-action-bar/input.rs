use crate::play::{Input, PlayView};
use oteryn_client_runtime::spell::ACTION_BAR_SLOTS;
use std::num::NonZeroU32;

impl PlayView {
    /// A spell hotkey: casts the locally bound server spell index. Entries past the bar are ignored and
    /// at most one press per bar slot waits for the next tick.
    pub fn cast(&mut self, spell: NonZeroU32) {
        if usize::try_from(spell.get()).is_ok_and(|slot| slot <= ACTION_BAR_SLOTS) {
            self.cursor_spell = None;
            self.queue(Input::Cast(spell));
        }
    }
}

pub(in crate::play) fn send_cast(link: &crate::play::PlayLink, spell: NonZeroU32) {
    if super::view::activate_extra(link, spell) {
        return;
    }
    if super::view::spell_waits(link, spell) {
        return;
    }
    cast_bound(link, spell);
}

/// Casts the learned spell of a slot without a saved action.
pub(super) fn cast_bound(link: &crate::play::PlayLink, spell: NonZeroU32) {
    use crate::play::mailbox::lock;
    let bound = {
        let mut mailbox = lock(&link.mailbox);
        crate::play::feature_0287_actor_spell_catalog::view::resolve_archive_bindings(&mut mailbox);
        let bound = mailbox.spell_bar.bar.spell(spell);
        if let Some(index) = bound
            && !mailbox.world_input_blocked()
            && mailbox
                .spell_catalog
                .catalog
                .entries()
                .iter()
                .find(|entry| entry.cast_index == index.get())
                .is_some_and(|entry| {
                    super::protocol::parameterless_cast_selected(&mailbox, &entry.words)
                })
        {
            super::protocol::send_parameter_cast(&mut mailbox, &link.commands, index, None);
            return;
        }
        bound
    };
    if let Some(bound) = bound {
        link.request_combat(crate::combat_input::CombatCommand::Cast(bound));
    }
}

impl crate::play::PlayLink {
    pub fn spell_bar_input(&self, events: &[oteryn_input_actions::NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::spell_action_bar::open_key(events) {
            return false;
        }
        crate::play::mailbox::lock(&self.mailbox).spell_bar.open = true;
        true
    }
    pub fn spell_bar_bind(&self, fields: &[String]) -> bool {
        let mut mailbox = crate::play::mailbox::lock(&self.mailbox);
        let applied = configure(&mut mailbox.spell_bar, fields);
        if applied {
            crate::play::feature_0287_actor_spell_catalog::view::manual_archive_bindings(
                &mut mailbox,
            );
        }
        applied
    }
}
pub(in crate::play) fn configure(
    panel: &mut oteryn_client_ui::spell_action_bar::ActionBarPanel,
    fields: &[String],
) -> bool {
    if !matches!(fields.len(), 4 | 12 | 36 | 150 | ACTION_BAR_SLOTS) {
        return false;
    }
    let mut next = panel.bar.clone();
    for (slot, text) in fields.iter().enumerate() {
        let spell = if text.trim().is_empty() {
            None
        } else {
            let Ok(id) = text.trim().parse::<NonZeroU32>() else {
                panel.feedback = tr!("Enter positive server cast indices").into();
                return false;
            };
            Some(id)
        };
        if !next.bind(slot, spell) {
            panel.feedback = tr!("Cast index is out of range").into();
            return false;
        }
    }
    panel.bar = next;
    panel.feedback = tr!("Bindings applied").into();
    true
}

#[cfg(any(test, feature = "test-support"))]
pub(in crate::play) fn submit(
    mailbox: &mut crate::play::mailbox::Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
    action: usize,
    fields: &[String],
) {
    if action == 0 {
        if configure(&mut mailbox.spell_bar, fields) {
            crate::play::feature_0287_actor_spell_catalog::view::manual_archive_bindings(mailbox);
        }
        return;
    }
    if mailbox.world_input_blocked() {
        return;
    }
    let Some(slot) = u32::try_from(action).ok().and_then(NonZeroU32::new) else {
        return;
    };
    if super::view::activate_extra_shared(mailbox, commands, slot) {
        return;
    }
    crate::play::feature_0287_actor_spell_catalog::view::resolve_archive_bindings(mailbox);
    if let Some(spell) = mailbox.spell_bar.bar.spell(slot) {
        let _ = commands.send(crate::combat_input::PlayCommand::Combat(
            crate::combat_input::CombatCommand::Cast(spell),
        ));
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(in crate::play) fn edit_slot(
    mailbox: &mut crate::play::mailbox::Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
    action: usize,
    fields: &[String],
) {
    let Some(slot) = fields
        .first()
        .and_then(|text| text.trim().parse::<usize>().ok())
        .filter(|slot| (1..=ACTION_BAR_SLOTS).contains(slot))
    else {
        mailbox.spell_bar.feedback = "Select a slot in the row".into();
        return;
    };
    if action == 8 {
        mailbox.spell_bar.feedback = if fields
            .get(4)
            .is_some_and(|key| super::view::bind_custom_key(mailbox, slot - 1, key))
        {
            "Saved hotkey".into()
        } else {
            "Choose an unused keyboard chord; reserved and duplicate keys are rejected".into()
        };
        return;
    }
    if action >= 3 {
        use super::view::{BarAction, PassiveAbility};
        let sub_type = if (9..=13).contains(&action) {
            match fields
                .get(8)
                .map(|value| value.trim())
                .filter(|value| !value.is_empty())
            {
                Some(value) => match value.parse::<u32>() {
                    Ok(value) => Some(value),
                    Err(_) => {
                        mailbox.spell_bar.feedback = "Enter a nonnegative item subtype".into();
                        return;
                    }
                },
                None => None,
            }
        } else {
            None
        };
        let extra = match action {
            3 => fields
                .get(2)
                .and_then(|text| text.trim().parse().ok())
                .map(|definition| BarAction::Equip {
                    definition,
                    upgrade_tier: fields
                        .get(6)
                        .and_then(|text| text.trim().parse().ok())
                        .unwrap_or(0),
                }),
            4 => fields.get(3).map(|text| BarAction::Text {
                text: text.clone(),
                send_automatically: fields
                    .get(7)
                    .is_none_or(|text| !matches!(text.trim(), "no" | "false" | "0")),
            }),
            5 => Some(BarAction::Passive {
                ability: PassiveAbility::BattleInstinct,
            }),
            6 => Some(BarAction::Passive {
                ability: PassiveAbility::Harmony,
            }),
            7 => Some(BarAction::Passive {
                ability: PassiveAbility::Serene,
            }),
            9..=13 => fields
                .get(2)
                .and_then(|text| text.trim().parse().ok())
                .map(|definition| BarAction::Use {
                    definition,
                    sub_type,
                    mode: match action {
                        9 => super::view::ItemUseMode::SelfActor,
                        10 => super::view::ItemUseMode::Target,
                        11 => super::view::ItemUseMode::Cursor,
                        13 => super::view::ItemUseMode::Use,
                        _ => super::view::ItemUseMode::CursorPosition,
                    },
                }),
            14 => Some(BarAction::Passive {
                ability: PassiveAbility::GiftOfLife,
            }),
            _ => None,
        };
        mailbox.spell_bar.feedback =
            if extra.is_some_and(|extra| super::view::set_extra(mailbox, slot - 1, extra)) {
                "Saved action assignment".into()
            } else {
                "Choose a carried item or valid text (1–1020 bytes)".into()
            };
        return;
    }
    if action == 2 {
        submit(mailbox, commands, slot, &[]);
        return;
    }
    let index = if action == 1 {
        None
    } else {
        let Some(index) = fields
            .get(1)
            .and_then(|text| text.trim().parse::<u32>().ok())
        else {
            mailbox.spell_bar.feedback = "Select a cast index from the live catalogue".into();
            return;
        };
        Some(index)
    };
    if let Some(index) = index {
        let aim = match fields.get(5).map(|text| text.trim()) {
            Some("facing") => Some(super::view::SpellAim::Facing),
            Some("cursor") => Some(super::view::SpellAim::Cursor),
            Some("self") => Some(super::view::SpellAim::SelfOrigin),
            Some("target") => Some(super::view::SpellAim::Target),
            _ => None,
        };
        if let Some(aim) = aim {
            let entry = mailbox
                .spell_catalog
                .catalog
                .entries()
                .iter()
                .find(|entry| entry.cast_index == index);
            let action = entry.map(|entry| super::view::BarAction::Spell {
                name: entry.name.clone(),
                words: entry.words.clone(),
                aim,
            });
            mailbox.spell_bar.feedback =
                if action.is_some_and(|action| super::view::set_extra(mailbox, slot - 1, action)) {
                    "Saved spell and aiming mode"
                } else {
                    "Choose a spell from the live catalogue"
                }
                .into();
            return;
        }
    }
    mailbox.spell_bar.feedback =
        if crate::play::feature_0287_actor_spell_catalog::view::assign_cast_index(
            mailbox,
            slot - 1,
            index,
        ) {
            "Saved slot assignment".into()
        } else {
            "That spell is absent from the live catalogue".into()
        };
}

#[cfg(any(test, feature = "test-support"))]
#[path = "tests/gift_of_life.rs"]
mod gift_of_life_tests;
