//! Live depot composition. The admitted World and session supply locker and Character authority.
use super::connection::{DepotObservation, UseCommand};
use super::equipment_move::native_for_move;
use super::item_ref_admission::{NativeItemWeights, definition_ref};
use super::item_view::{ItemKey, ItemViewContinuity, SessionItemView};
use super::{AdmittedSession, ComposedFreshAdmission};
use crate::content::item_ref::ItemDefinitionIndex;
use crate::durability::character_depot::CharacterDepotPage;
use crate::durability::item_loop_move::{DepotMove, LoopMoveRefusal, LoopMoveReplay};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::depot::{
    DepotAction, DepotEntry, DepotIntent, DepotOutcome, DepotReply, DepotRequest,
    decode_depot_request, encode_depot_reply, encode_depot_request,
};
use oteryn_protocol_oteryn::world_spatial::ActorPosition;
use sha2::{Digest, Sha256};

fn empty(intent: DepotIntent, outcome: DepotOutcome) -> DepotObservation {
    DepotObservation {
        items: Vec::new(),
        reply: DepotReply {
            outcome,
            town: None,
            box_number: intent.box_number,
            page: intent.page,
            total: 0,
            entries: Vec::new(),
        },
    }
}

pub(super) const LOCKER_REACH: i32 = 1;

/// The nearest visible authored locker, with deterministic position/ordinal tie-breaking.
pub(super) fn locker(at: &super::bundle_map_position::BundleMapPosition<'_>) -> Option<u16> {
    locker_in(&at.map.overlay, &at.map.facts, at.at, LOCKER_REACH)
}

pub(super) fn locker_within(map: &BundleMap, center: ActorPosition, radius: i32) -> Option<u16> {
    locker_in(&map.overlay, &map.facts, center, radius)
}

pub(super) fn locker_in(
    overlay: &crate::map::overlay::ChannelOverlay,
    facts: &crate::map::facts::BundleFacts,
    center: ActorPosition,
    radius: i32,
) -> Option<u16> {
    let mut found = Vec::new();
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            let pos = TilePos {
                x: match center.x.checked_add(dx).and_then(|x| u16::try_from(x).ok()) {
                    Some(x) => x,
                    None => continue,
                },
                y: match center.y.checked_add(dy).and_then(|y| u16::try_from(y).ok()) {
                    Some(y) => y,
                    None => continue,
                },
                floor: i8::try_from(center.floor).ok()?,
            };
            let Some(tile) = overlay.base().tile(pos.x, pos.y, pos.floor) else {
                continue;
            };
            let tile_overlay = overlay.tile(pos);
            for (ordinal, _) in tile
                .depths()
                .iter()
                .filter(|depth| **depth == 0)
                .enumerate()
            {
                let Ok(ordinal) = u8::try_from(ordinal) else {
                    continue;
                };
                if tile_overlay
                    .as_ref()
                    .is_some_and(|overlay| overlay.is_hidden(ordinal))
                {
                    continue;
                }
                if let Some(town) = facts.depot_at(pos, ordinal) {
                    found.push((dx.abs().max(dy.abs()), pos.x, pos.y, ordinal, town));
                }
            }
        }
    }
    found.sort_unstable();
    found.first().map(|entry| entry.4)
}

pub(super) async fn execute(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    request: DepotRequest,
    selected_item: Option<ItemKey>,
) -> Option<DepotObservation> {
    let DepotRequest {
        intent,
        slot,
        cross_town,
    } = request;
    let Some(fence) = command.item_fence else {
        return Some(empty(intent, DepotOutcome::Rejected));
    };
    let current = super::FreshAdmissionStore::from_root(admission.root.clone())
        .current_session_at(command.game_session_id)
        .await
        .ok()?
        .0;
    if current.session_state() != super::GameSessionState::Active
        || super::item_fence_of(current) != Some(fence)
    {
        return Some(empty(intent, DepotOutcome::Rejected));
    }
    let command_ref = CommandRef::new(
        command.game_session_id,
        CommandId::new(command.command_id).ok()?,
    );
    let access = receipt_access(request)?;
    // Replay before resolving ephemeral source handles/ordinals. No second effect after a lost reply.
    let replay = if intent.action == DepotAction::Browse {
        LoopMoveReplay::Absent
    } else {
        admission
            .root
            .read_depot_move_replay(admission.character, fence.character_id, command_ref, access)
            .await
            .ok()?
    };
    if replay == LoopMoveReplay::Conflicting {
        return Some(empty(intent, DepotOutcome::Rejected));
    }
    let refused = |outcome| {
        empty(
            intent,
            if replay == LoopMoveReplay::Moved {
                DepotOutcome::Moved
            } else {
                outcome
            },
        )
    };
    let permit = admission.optional_spell_lane_permit().await?;
    if intent.action != DepotAction::Browse
        && !admission
            .states
            .player_trades
            .physical_service(command.game_session_id)
    {
        return Some(refused(DepotOutcome::Rejected));
    }
    let (native, locker_town, target_exists) = {
        let mut runtime = admission.runtime.lock().await;
        let states = admission.states.spell_states.lock().await;
        let native = native_for_move(
            &runtime,
            admission.active_generation,
            states.is_dead(actor),
            states.has_pending_spell_commit(actor, command.game_session_id),
        );
        let at = super::bundle_map_position(&mut runtime, admission.movement_cells(), actor);
        let locker_town = at.as_ref().and_then(locker);
        let target_exists = cross_town
            && intent.town.is_some_and(|town| {
                at.as_ref()
                    .is_some_and(|at| at.map.facts.has_depot_town(town))
            });
        (native, locker_town, target_exists)
    };
    let Some(native) = native else {
        return Some(refused(DepotOutcome::Rejected));
    };
    let Some(locker_town) = locker_town else {
        return Some(refused(DepotOutcome::NoLocker));
    };
    let town = match intent.town {
        Some(town) if target_exists || (!cross_town && town == locker_town) => town,
        None if !cross_town => locker_town,
        _ => return Some(refused(DepotOutcome::Stale)),
    };
    let mut outcome = match replay {
        LoopMoveReplay::Absent => DepotOutcome::Opened,
        LoopMoveReplay::Moved => DepotOutcome::Moved,
        LoopMoveReplay::Conflicting => DepotOutcome::Rejected,
    };
    let mut page = admission
        .root
        .read_depot_page(
            admission.character,
            fence.character_id,
            town,
            intent.box_number,
            intent.page,
        )
        .await
        .ok()?;
    if replay == LoopMoveReplay::Absent && intent.action != DepotAction::Browse {
        let item = match intent.action {
            DepotAction::Deposit(_) => match selected_item {
                Some(ItemKey::Instance(item)) => Some(item),
                _ => None,
            },
            DepotAction::Withdraw(ordinal) => page
                .entries
                .iter()
                .find(|entry| {
                    entry.ordinal == ordinal
                        && selected_item == Some(ItemKey::Instance(entry.item.item_instance_id))
                })
                .map(|entry| entry.item.item_instance_id),
            DepotAction::WithdrawDisplayed(_) => match selected_item {
                Some(ItemKey::Instance(item))
                    if page
                        .entries
                        .iter()
                        .any(|entry| entry.item.item_instance_id == item) =>
                {
                    Some(item)
                }
                _ => None,
            },
            DepotAction::Browse => None,
        };
        outcome = if let Some(item) = item {
            // Read the existing native gate at this decision, never a client tier or stored grant.
            let access = DepotMove {
                premium: admission
                    .session_premium_gate(command.game_session_id)
                    .await,
                ..access
            };
            let committed = admission
                .root
                .commit_depot_move_at(
                    &permit,
                    admission.character,
                    admission.holder,
                    &fence,
                    command_ref,
                    &NativeItemWeights(native).for_admission(admission),
                    access,
                    item,
                    slot,
                )
                .await
                .ok()?;
            match committed {
                Ok(_) => DepotOutcome::Moved,
                Err(LoopMoveRefusal::Stale) => DepotOutcome::Stale,
                Err(LoopMoveRefusal::NoRoom) => DepotOutcome::Full,
                Err(LoopMoveRefusal::NoBackpack) => DepotOutcome::NoBackpack,
                Err(LoopMoveRefusal::Overweight) => DepotOutcome::Overweight,
                Err(
                    LoopMoveRefusal::NotSupported
                    | LoopMoveRefusal::WeightUnknown
                    | LoopMoveRefusal::NotPickupable,
                ) => DepotOutcome::Unsupported,
                Err(
                    LoopMoveRefusal::Rejected
                    | LoopMoveRefusal::Blocked
                    | LoopMoveRefusal::HouseAccess,
                ) => DepotOutcome::Rejected,
            }
        } else {
            DepotOutcome::Stale
        };
        if outcome == DepotOutcome::Moved {
            page = admission
                .root
                .read_depot_page(
                    admission.character,
                    fence.character_id,
                    town,
                    intent.box_number,
                    intent.page,
                )
                .await
                .ok()?;
            admission
                .states
                .attack
                .lock()
                .await
                .forget_weapon(actor, command.game_session_id);
        }
    }
    // The page read (including a post-commit refresh) can wait while reconnect
    // displaces this connection. Retain the lane and recheck the full session
    // fence before publishing any current town/page identities. A committed
    // move still keeps its terminal result, without granting an open view.
    let current = super::FreshAdmissionStore::from_root(admission.root.clone())
        .current_session_at(command.game_session_id)
        .await
        .ok()?
        .0;
    if current.session_state() != super::GameSessionState::Active
        || super::item_fence_of(current) != Some(fence)
        || admission
            .runtime
            .lock()
            .await
            .player_control_facts(actor, command.game_session_id)
            .is_err()
    {
        return Some(empty(
            intent,
            if outcome == DepotOutcome::Moved {
                DepotOutcome::Moved
            } else {
                DepotOutcome::Rejected
            },
        ));
    }
    // The live lane stays held while projecting the exact page read above.
    observe_page(native.item_index()?, intent, town, outcome, page)
}

pub(super) async fn recover(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    command: CommandRef,
    original: &DepotRecovery,
    wire: &[u8],
    lost: &AdmittedSession,
) -> Option<(DepotReply, Option<RecoveredDepotPage>)> {
    let request =
        decode_depot_request(wire, lost.continuity.selected_capabilities.as_slice()).ok()?;
    let intent = request.intent;
    match admission
        .root
        .read_depot_move_replay(
            admission.character,
            original.fence.character_id,
            command,
            receipt_access(request)?,
        )
        .await
        .ok()?
    {
        LoopMoveReplay::Conflicting => return None,
        LoopMoveReplay::Absent => return Some((empty(intent, DepotOutcome::Rejected).reply, None)),
        LoopMoveReplay::Moved => {}
    }

    // The move is settled. The page is best-effort presentation under a separate
    // bound, so a stale definition or a failed read cannot keep its ordinal pending.
    let page = tokio::time::timeout(
        super::COMMAND_HOLDER_WINDOW,
        recover_page(admission, intent, original, lost),
    )
    .await;
    Some(match page {
        Ok(Some((reply, page))) => (reply, Some(page)),
        _ => (empty(intent, DepotOutcome::Moved).reply, None),
    })
}

pub(super) struct DepotRecovery {
    pub fence: CurrentCharacterItemFence,
    previous_items: Vec<(u64, [u8; 16])>,
    needs_browse: bool,
}

impl DepotRecovery {
    pub(super) fn new(fence: CurrentCharacterItemFence, view: Option<&SessionItemView>) -> Self {
        Self {
            fence,
            previous_items: view
                .map(|view| view.depot_items.clone())
                .unwrap_or_default(),
            needs_browse: view.is_some_and(|view| view.depot_withdraw_needs_browse),
        }
    }
}

#[derive(Clone)]
pub(super) struct RecoveredDepotPage {
    pub generation: u64,
    handle_counter: u64,
    open_depot: (u16, u8),
    selection: Option<(u16, u8, u32)>,
    items: Vec<(u64, [u8; 16])>,
    needs_browse: bool,
}

impl RecoveredDepotPage {
    pub(super) fn restore(self, mut continuity: ItemViewContinuity) -> SessionItemView {
        // Reserve the recovered display ordinals before the snapshot issues
        // fresh handles. The successor must never reuse these values.
        continuity.handle_counter = continuity.handle_counter.max(self.handle_counter);
        let mut view = SessionItemView::resume(continuity);
        view.open_depot = Some(self.open_depot);
        view.depot_selection = self.selection;
        view.depot_items = self.items;
        view.depot_withdraw_needs_browse = self.needs_browse;
        view
    }
}

async fn recover_page(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    intent: DepotIntent,
    original: &DepotRecovery,
    lost: &AdmittedSession,
) -> Option<(DepotReply, RecoveredDepotPage)> {
    let town = intent.town?;
    let page = admission
        .root
        .read_depot_page(
            admission.character,
            original.fence.character_id,
            town,
            intent.box_number,
            intent.page,
        )
        .await
        .ok()?;
    let index = {
        let runtime = admission.runtime.lock().await;
        super::item_ref_admission::pinned_index(&runtime, admission.active_generation)?
    };
    let observation = observe_page(index, intent, town, DepotOutcome::Moved, page)?;
    let manual_sort = lost
        .continuity
        .selected_capabilities
        .contains(oteryn_protocol_oteryn::item_view::CAPABILITY_CONTAINER_MANUAL_SORT_V1);
    let mut view = SessionItemView::resume(lost.continuity.item_view);
    view.depot_withdraw_needs_browse = original.needs_browse;
    let reply = present_page(
        Some(&mut view),
        intent,
        observation,
        manual_sort,
        &original.previous_items,
    )?;
    encode_depot_reply(&reply).ok()?;
    let retained = RecoveredDepotPage {
        generation: original.fence.connection_generation.get().checked_add(1)?,
        handle_counter: view.continuity().handle_counter,
        open_depot: view.open_depot?,
        selection: view.depot_selection,
        items: view.depot_items,
        needs_browse: view.depot_withdraw_needs_browse,
    };
    Some((reply, retained))
}

fn receipt_access(request: DepotRequest) -> Option<DepotMove> {
    let intent = request.intent;
    Some(DepotMove {
        town: intent.town.unwrap_or(0),
        premium: crate::domain::premium::PremiumGate::CLOSED,
        box_number: intent.box_number,
        deposit: matches!(intent.action, DepotAction::Deposit(_)),
        // The canonical digest includes the slot and any cross-town opt-in.
        request_digest: Sha256::digest(encode_depot_request(request).ok()?).into(),
    })
}

fn observe_page(
    index: &ItemDefinitionIndex,
    intent: DepotIntent,
    town: u16,
    outcome: DepotOutcome,
    page: CharacterDepotPage,
) -> Option<DepotObservation> {
    // Preserve the native identities from this exact post-move page read; an ordinal
    // is a depot-local address, never an ItemInstanceId.
    let items = page
        .entries
        .iter()
        .map(|entry| (entry.ordinal, entry.item.item_instance_id))
        .collect();
    let entries = page
        .entries
        .into_iter()
        .map(|entry| {
            Some(DepotEntry {
                ordinal: entry.ordinal,
                definition: definition_ref(index, &entry.item.definition)?.get(),
                count: entry.item.quantity,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(DepotObservation {
        items,
        reply: DepotReply {
            outcome,
            town: Some(town),
            box_number: intent.box_number,
            page: intent.page,
            total: page.total,
            entries,
        },
    })
}

pub(super) fn present_page(
    view: Option<&mut SessionItemView>,
    intent: DepotIntent,
    mut observation: DepotObservation,
    manual_sort: bool,
    previous_items: &[(u64, [u8; 16])],
) -> Option<DepotReply> {
    let mut reply = observation.reply;
    let opened = matches!(reply.outcome, DepotOutcome::Opened | DepotOutcome::Moved);
    // A historical MOVED receipt can arrive without a current town or page.
    // An encodable current page can issue selection ordinals. Text writing still
    // records only successful opens and moves, and independently rechecks reach.
    if let Some(view) = view
        && reply.box_number == intent.box_number
        && reply.page == intent.page
        && (opened || manual_sort)
        && oteryn_protocol_oteryn::depot::encode_depot_reply(&reply).is_ok()
        && observation.items.len() == reply.entries.len()
        && observation
            .items
            .iter()
            .zip(&reply.entries)
            .all(|((ordinal, _), entry)| *ordinal == entry.ordinal)
        && !observation
            .items
            .iter()
            .enumerate()
            .any(|(index, (_, item))| {
                observation.items[..index]
                    .iter()
                    .any(|(_, previous)| previous == item)
            })
        && let Some(town) = reply.town
    {
        if manual_sort {
            // A refreshed page always gets new ordinals, even when a
            // durable receipt is replayed or the box order did not change.
            let next = view.reserve_depot_ordinals(reply.entries.len())?;
            for (offset, (entry, (ordinal, _))) in reply
                .entries
                .iter_mut()
                .zip(&mut observation.items)
                .enumerate()
            {
                *ordinal = next - offset as u64;
                entry.ordinal = *ordinal;
            }
            view.depot_selection = Some((town, reply.box_number, reply.page));
        } else if intent.action == DepotAction::Browse {
            view.depot_withdraw_needs_browse = false;
        } else {
            // Legacy pages expose storage ordinals, which a move can reassign.
            view.depot_withdraw_needs_browse |=
                previous_items.iter().any(|(old_ordinal, old_id)| {
                    observation
                        .items
                        .iter()
                        .any(|(ordinal, id)| ordinal == old_ordinal && id != old_id)
                });
        }
        if opened {
            view.open_depot = Some((town, reply.box_number));
        }
        view.depot_items = observation.items;
    } else if manual_sort && !reply.entries.is_empty() {
        return None;
    }
    Some(reply)
}
