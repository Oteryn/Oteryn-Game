use super::*;
use oteryn_client_runtime::server_mechanic::{
    CommandStatus, ServerMechanicCommand, ServerMechanicResponse,
};
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    LootAll,
    Managed(super::DestinationEdit),
    Corpse([u8; 16]),
    Item(oteryn_client_runtime::inventory::ItemHandle),
    Add {
        mode: QuickLootFilterMode,
        definition: u32,
    },
    Remove {
        mode: QuickLootFilterMode,
        definition: u32,
    },
    Clear(QuickLootFilterMode),
    Select(QuickLootFilterMode),
    Destination {
        category: Option<QuickLootCategory>,
        recipient: QuickLootRecipient,
        id: Option<[u8; 16]>,
        fallback: bool,
    },
}

impl Panel {
    pub fn apply_stash_filter_edit(&mut self, definition: u32, add: bool) {
        let Some(mode) = self.active_filter_mode else {
            self.skipped.remove(&definition);
            self.accepted.remove(&definition);
            return;
        };
        let list = if mode == QuickLootFilterMode::Accept {
            &mut self.accepted
        } else {
            &mut self.skipped
        };
        let action = if add {
            list.insert(definition);
            Action::Add { mode, definition }
        } else {
            list.remove(&definition);
            Action::Remove { mode, definition }
        };
        self.record_edit(action);
    }

    fn record_edit(&mut self, action: Action) {
        if self.confirmed.len() == 100 {
            self.confirmed.remove(0);
        }
        self.confirmed.push(action);
    }
}

pub fn request(panel: &mut Panel, action: Action) -> Option<ServerMechanicCommand> {
    if !panel.selected || panel.pending.is_some() {
        return None;
    }
    let mut wire = QuickLootRequest {
        action: QuickLootAction::LootAll,
        corpse: None,
        category: None,
        recipient: None,
        recipient_id: None,
        fallback_to_main: false,
        filter_mode: None,
        filter_definition_ref: None,
    };
    match &action {
        Action::Managed(_) => return None,
        Action::LootAll => {}
        Action::Item(handle) => {
            wire.action = QuickLootAction::Click;
            if panel.handles_selected {
                wire.corpse = Some(encode_target_handle(*handle));
            }
        }
        Action::Corpse(id) => {
            wire.action = QuickLootAction::Click;
            wire.corpse = Some(*id);
        }
        Action::Add { mode, definition } | Action::Remove { mode, definition } => {
            wire.action = if matches!(action, Action::Add { .. }) {
                QuickLootAction::FilterAdd
            } else {
                QuickLootAction::FilterRemove
            };
            wire.filter_mode = Some(*mode);
            wire.filter_definition_ref = Some(*definition);
        }
        Action::Clear(mode) => {
            wire.action = QuickLootAction::FilterClear;
            wire.filter_mode = Some(*mode);
        }
        Action::Select(mode) => {
            wire.action = QuickLootAction::FilterSelect;
            wire.filter_mode = Some(*mode);
        }
        Action::Destination {
            category,
            recipient,
            id,
            fallback,
        } => {
            wire.action = QuickLootAction::Assign;
            wire.category = *category;
            wire.recipient = Some(*recipient);
            wire.recipient_id = *id;
            wire.fallback_to_main = *fallback;
        }
    }
    // Command 6253 carries negotiated item handles and implicit Gold Pouch assignments.
    let command = match action {
        Action::Item(_) if panel.handles_selected => crate::quick_loot_target_handles::request(
            crate::quick_loot_v2::target_version(panel),
            &wire,
        ),
        Action::Destination {
            recipient: QuickLootRecipient::GoldPouch,
            id: None,
            ..
        } if panel.v2_selected && panel.handles_selected => {
            crate::quick_loot_target_handles::request(QuickLootTargetVersion::V2, &wire)
        }
        Action::Item(handle) => encode_quick_loot_view_request(&wire, handle).map(command_114),
        _ => encode_quick_loot_request(&wire).map(command_114),
    };
    let Ok(command) = command else {
        panel.feedback = tr!("Choose valid loot details").into();
        return None;
    };
    panel.pending = Some(action);
    panel.feedback = tr!("Waiting for the server").into();
    Some(command)
}
fn command_114(payload: Vec<u8>) -> ServerMechanicCommand {
    ServerMechanicCommand {
        capability: 98,
        command_type: 114,
        payload,
    }
}
impl Action {
    fn takes_loot(&self) -> bool {
        matches!(self, Self::LootAll | Self::Corpse(_) | Self::Item(_))
    }
}
/// What a refused loot run says to the player; `None` for an accepted one and for settings.
/// Ask before `apply_result` takes the request.
pub fn refusal_notice(panel: &Panel, response: &ServerMechanicResponse) -> Option<&'static str> {
    use QuickLootRefusal as Refusal;
    if !panel.pending.as_ref().is_some_and(Action::takes_loot) {
        return None;
    }
    if matches!(
        response.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) && decode_quick_loot_result(&response.payload).is_ok()
    {
        return None;
    }
    let reason = decode_quick_loot_refusal(&response.payload)
        .ok()
        .filter(|_| response.status == CommandStatus::Rejected);
    Some(match reason {
        Some(Refusal::Stale) => tr!("Item is no longer available"),
        Some(Refusal::NoBackpack) => tr!("Equip a main backpack first"),
        Some(Refusal::NoRoom) => tr!("There is not enough room"),
        Some(Refusal::Overweight) => tr!("This object is too heavy for you to carry."),
        Some(Refusal::Busy) => tr!("The server is busy. Try again."),
        Some(Refusal::PremiumRequired) => tr!("Premium required"),
        _ => tr!("Loot request refused or invalid reply; try again"),
    })
}
/// Apply a server answer. Returns whether it confirmed a loot run,
/// whose result line belongs in the Loot tab.
pub fn apply_result(panel: &mut Panel, response: &ServerMechanicResponse) -> bool {
    let Some(action) = panel.pending.take() else {
        return false;
    };
    let accepted = matches!(
        response.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    );
    if accepted
        && response.payload.is_empty()
        && panel.v2_selected
        && matches!(
            action,
            Action::Destination {
                recipient: QuickLootRecipient::GoldPouch,
                id: None,
                ..
            }
        )
        && let Action::Destination { category, .. } = &action
    {
        panel.destinations.retain(|previous| {
            !matches!(previous, Action::Destination { category: previous, .. } if previous == category)
        });
        panel.destinations.push(action.clone());
        panel.record_edit(action);
        panel.saved_destinations = None;
        panel.destinations_refresh |= panel.destinations_selected;
        panel.feedback = tr!("Confirmed by the server").into();
        return false;
    }
    if accepted && let Ok(result) = decode_quick_loot_result(&response.payload) {
        let looted = action.takes_loot();
        if !looted {
            match &action {
                Action::Add { mode, definition } => {
                    panel.active_filter_mode = Some(*mode);
                    let list = if *mode == QuickLootFilterMode::Accept {
                        &mut panel.accepted
                    } else {
                        &mut panel.skipped
                    };
                    list.insert(*definition);
                }
                Action::Remove { mode, definition } => {
                    panel.active_filter_mode = Some(*mode);
                    let list = if *mode == QuickLootFilterMode::Accept {
                        &mut panel.accepted
                    } else {
                        &mut panel.skipped
                    };
                    list.remove(definition);
                }
                Action::Clear(mode) => {
                    panel.active_filter_mode = Some(*mode);
                    if *mode == QuickLootFilterMode::Accept {
                        panel.accepted.clear();
                    } else {
                        panel.skipped.clear();
                    }
                }
                Action::Select(mode) => panel.active_filter_mode = Some(*mode),
                Action::Destination { category, .. } => {
                    panel.destinations.retain(|previous| {
                        !matches!(previous,
                        Action::Destination { category: previous, .. } if previous == category)
                    });
                    panel.destinations.push(action.clone());
                }
                _ => {}
            }
            panel.record_edit(action);
        }
        panel.result = Some(result);
        panel.feedback = tr!("Confirmed by the server").into();
        return looted;
    }
    if !accepted {
        panel.result = None;
    }
    panel.feedback = tr!("Loot request refused or invalid reply; try again").into();
    false
}

#[cfg(test)]
#[test]
fn item_click_uses_target_handles_only_when_negotiated() -> Result<(), Box<dyn std::error::Error>> {
    let handle = oteryn_client_runtime::inventory::ItemHandle::new(42).ok_or("item handle")?;
    let mut panel = Panel {
        selected: true,
        ..Panel::default()
    };
    let legacy = request(&mut panel, Action::Item(handle)).ok_or("view command")?;
    assert_eq!((legacy.capability, legacy.command_type), (98, 114));
    assert_eq!(
        decode_quick_loot_view_request(&legacy.payload, |seen| (seen == handle).then_some([1; 16]))
            .map(|decoded| decoded.action),
        Ok(QuickLootAction::Click)
    );
    panel.pending = None;
    panel.handles_selected = true;
    let handles = request(&mut panel, Action::Item(handle)).ok_or("handle command")?;
    assert_eq!((handles.capability, handles.command_type), (799, 6253));
    // The pending item survives until the answer, which loots one item.
    assert_eq!(panel.pending, Some(Action::Item(handle)));
    // Corpse UUIDs and filter edits stay on command 114.
    panel.pending = None;
    let corpse = request(&mut panel, Action::Corpse([3; 16])).ok_or("corpse command")?;
    assert_eq!((corpse.capability, corpse.command_type), (98, 114));
    Ok(())
}
