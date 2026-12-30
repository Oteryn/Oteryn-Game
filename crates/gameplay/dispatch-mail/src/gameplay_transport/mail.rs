//! Composition for MAIL_V1 through the same admitted command dispatch boundary.

#[path = "mail/host.rs"]
mod host;
#[path = "mail_text.rs"]
mod text;
pub use host::{MailHost, MailSpellStates};
use oteryn_gameplay_dispatch_core::gameplay_transport::mail::mailbox;
use oteryn_gameplay_dispatch_core::gameplay_transport::mail::receipt::Receipt;
#[cfg(any(test, feature = "test-support"))]
pub use text::MAIL_TEXT_CHECKOUT_BARRIER;

use self::mailbox::{mailbox_ordinals, reachable_mailbox};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{CommandId, CommandRef, ExactActorRef, GameSessionId};
use oteryn_gameplay_durability::durability::mail::{
    MailPostOutcome, MailPostRefusal, MailPostReplay, MailPostTarget,
};
use oteryn_protocol_oteryn::mail::{MailIntent, MailOutcome, decode_intent};

#[cfg(any(test, feature = "test-support"))]
use host::test_use_writer;
use host::{
    AdmittedSession, Hosted, ItemKey, ItemMutationReceipt, LoopMoveRefusal, LoopMoveResult,
    UseReceipt, bundle_map_position, checkout_outcome, park_command, pinned_index,
    record_read_failed, record_use_error,
};

fn retain_receipt(
    owner: &Hosted<'_, '_, '_, '_, impl MailHost>,
    fence: CurrentCharacterItemFence,
    command: CommandRef,
    receipt: Receipt,
) {
    owner.host.set_use_receipt(
        command,
        UseReceipt::Mail(fence, std::sync::Arc::new(receipt)),
    );
}

pub async fn recover(
    owner: &Hosted<'_, '_, '_, '_, impl MailHost>,
    command: CommandRef,
    fence: CurrentCharacterItemFence,
    receipt: &Receipt,
) -> Option<()> {
    let outcome = match receipt {
        Receipt::Post { item, mailbox } => match owner
            .root
            .read_admitted_mail_post_receipt(
                owner.character,
                owner.holder,
                fence,
                command,
                *item,
                *mailbox,
            )
            .await
            .ok()??
        {
            MailPostReplay::Posted => MailOutcome::Posted,
            MailPostReplay::Absent | MailPostReplay::Conflicting => MailOutcome::Rejected,
        },
        Receipt::Text(binding) => owner
            .root
            .reconcile_item_text_rewrite(owner.character, binding)
            .await
            .ok()?
            .map_or(MailOutcome::Rejected, |_| MailOutcome::TextWritten),
    };
    owner
        .host
        .complete_reconciled(command, false, &[outcome as u8])
}

fn failed_write(error: crate::durability::DurabilityError) -> Option<MailOutcome> {
    use crate::durability::DurabilityError;
    if let Some(busy) = checkout_outcome(&error) {
        park_command(busy);
        return None;
    }
    match error {
        DurabilityError::CommitTransactionTimeout | DurabilityError::CommitRejected => {
            Some(MailOutcome::Rejected)
        }
        error => {
            if !record_use_error(&error) {
                record_read_failed();
            }
            None
        }
    }
}

pub async fn execute(
    owner: &Hosted<'_, '_, '_, '_, impl MailHost>,
    actor: ExactActorRef,
    admitted: AdmittedSession,
    command_id: u64,
    payload: &[u8],
    item: Option<ItemKey>,
    mailbox: Option<ItemKey>,
) -> Option<MailOutcome> {
    if !admitted
        .continuity
        .selected_capabilities
        .contains(u32::from(oteryn_protocol_oteryn::mail::CAPABILITY_MAIL_V1))
    {
        return Some(MailOutcome::Rejected);
    }
    match decode_intent(payload) {
        Ok(MailIntent::WriteText { text, .. }) => {
            return text::execute(owner, actor, admitted, command_id, item, text).await;
        }
        Ok(MailIntent::Post {
            item_handle,
            mailbox_handle,
        }) if item_handle != 0 && mailbox_handle != 0 => {}
        _ => return Some(MailOutcome::Rejected),
    }
    let Some(fence) = admitted.item_fence else {
        return Some(MailOutcome::Rejected);
    };
    let wire: [u8; 17] = payload.try_into().ok()?;
    let reference = CommandRef::new(admitted.game_session_id, CommandId::new(command_id).ok()?);
    let replay = async {
        match owner
            .root
            .replay_direct_mail(owner.character, owner.holder, fence, reference, wire)
            .await
        {
            Ok(receipt) => Some(receipt.map_or(MailOutcome::Rejected, wire_post_outcome)),
            Err(error) => failed_write(error),
        }
    };
    let (Some(ItemKey::Instance(item)), Some(ItemKey::MapBase { placement_key, .. })) =
        (item, mailbox)
    else {
        return replay.await;
    };
    let Some(target) = mailbox_target(owner, actor, admitted.game_session_id, placement_key).await
    else {
        return replay.await;
    };
    if matches!(
        fence.runtime_scope,
        crate::foundation::RuntimeScopeRefV1::Channel { .. }
    ) {
        retain_receipt(
            owner,
            fence,
            reference,
            Receipt::Post {
                item,
                mailbox: placement_key,
            },
        );
    }
    let write = owner.root.post_admitted_mail_intent(
        owner.character,
        owner.holder,
        fence,
        command_id,
        item,
        target,
        Some(wire),
    );
    #[cfg(any(test, feature = "test-support"))]
    let write = test_use_writer(write);
    match write.await {
        Ok(outcome) => Some(wire_post_outcome(outcome)),
        Err(error) => failed_write(error),
    }
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static MAILBOX_MOVE_RESPONSE_WITHHELD: std::cell::Cell<bool>;
}

/// A carried letter or parcel moved onto a mailbox tile posts it, as Canary `Tile::addThing`
/// hands the thing to the tile's mailbox (`tile.cpp:1695`) and `Mailbox::sendItem` moves it into
/// the recipient's Inbox (`mailbox.cpp:74`). Ordinary non-mail items return `None` so
/// the regular ground move can continue.
pub async fn post_moved(
    owner: &Hosted<'_, '_, '_, '_, impl MailHost>,
    fence: CurrentCharacterItemFence,
    command: CommandRef,
    item: [u8; 16],
    mailbox: MailPostTarget,
) -> Option<LoopMoveResult> {
    owner.host.mark_item_mutation(
        command,
        ItemMutationReceipt::MailboxPost {
            item,
            mailbox: mailbox.placement_key(),
        },
    );
    let post = owner.root.post_admitted_mail_with_target(
        owner.character,
        owner.holder,
        fence,
        command.command_id().get(),
        item,
        mailbox,
    );
    #[cfg(any(test, feature = "test-support"))]
    let post = async {
        if MAILBOX_MOVE_RESPONSE_WITHHELD.try_with(|_| ()).is_ok() {
            let (result, reached) = crate::durability::with_stalled_commit_response(post).await;
            let _ = MAILBOX_MOVE_RESPONSE_WITHHELD.try_with(|withheld| withheld.set(reached));
            result
        } else {
            post.await
        }
    };
    match post.await {
        Ok(MailPostOutcome::Posted | MailPostOutcome::AlreadyPosted) => {
            Some(LoopMoveResult::Committed)
        }
        Ok(MailPostOutcome::Refused(MailPostRefusal::NotMailable)) => {
            owner
                .host
                .mark_item_mutation(command, ItemMutationReceipt::Move);
            None
        }
        Ok(MailPostOutcome::Refused(_)) => Some(LoopMoveResult::Refused(LoopMoveRefusal::Rejected)),
        Err(error) => Some(
            checkout_outcome(&error).map_or(LoopMoveResult::Unknown, LoopMoveResult::HolderBusy),
        ),
    }
}

/// The posted-to map entry must be an unhidden authored mailbox next to the living actor, on
/// its floor: the reach every other map destination of an item move has (`loop_move` in_reach).
/// Canary posts on any move into a mailbox (`mailbox.cpp:18`), so its throw range of 15 and line
/// of sight (`game.cpp:2221`) would also admit a farther mailbox; Oteryn keeps its move reach.
async fn mailbox_target(
    owner: &Hosted<'_, '_, '_, '_, impl MailHost>,
    actor: ExactActorRef,
    session: GameSessionId,
    placement_key: u64,
) -> Option<MailPostTarget> {
    let (pos, ordinal) = crate::map::view::placement_of(placement_key)?;
    let mut runtime = owner.runtime.lock().await;
    if runtime.player_control_facts(actor, session).is_err()
        || owner.host.lock_spell_states().await.is_dead(actor)
    {
        return None;
    }
    let index = pinned_index(&runtime, owner.active_generation)?;
    let at = bundle_map_position(&mut runtime, &owner.movement_cells, actor)?;
    if i64::from(at.at.floor) == i64::from(pos.floor)
        && (i64::from(at.at.x) - i64::from(pos.x)).abs() <= 1
        && (i64::from(at.at.y) - i64::from(pos.y)).abs() <= 1
        && mailbox_ordinals(at.map, index, pos).contains(&ordinal)
    {
        reachable_mailbox(pos, placement_key)
    } else {
        Some(MailPostTarget::ReplayOnly(placement_key))
    }
}

/// The transport owns decoding only. The implementation owns handle reach,
/// Content and session fencing, replay, and the atomic database transaction.
pub trait MailCommandOwner {
    fn post(&mut self, item_handle: u64, mailbox_handle: u64) -> MailPostOutcome;
    fn write_text(&mut self, item_handle: u64, text: &str) -> MailOutcome;
}

pub fn dispatch_mail(owner: &mut impl MailCommandOwner, payload: &[u8]) -> MailOutcome {
    match decode_intent(payload) {
        Ok(MailIntent::Post {
            item_handle,
            mailbox_handle,
        }) => wire_post_outcome(owner.post(item_handle, mailbox_handle)),
        Ok(MailIntent::WriteText { item_handle, text }) => owner.write_text(item_handle, &text),
        Err(_) => MailOutcome::Rejected,
    }
}

fn wire_post_outcome(outcome: MailPostOutcome) -> MailOutcome {
    match outcome {
        MailPostOutcome::Posted | MailPostOutcome::AlreadyPosted => MailOutcome::Posted,
        MailPostOutcome::Refused(refusal) => match refusal {
            MailPostRefusal::UnknownRecipient => MailOutcome::UnknownRecipient,
            MailPostRefusal::RecipientCannotReceiveParcels => {
                MailOutcome::RecipientCannotReceiveParcels
            }
            MailPostRefusal::NotMailable | MailPostRefusal::UnsupportedSource => {
                MailOutcome::NotMailable
            }
            MailPostRefusal::RecipientInboxFull => MailOutcome::RecipientInboxFull,
            MailPostRefusal::Exhausted => MailOutcome::Exhausted,
            MailPostRefusal::MailboxOutOfReach
            | MailPostRefusal::PostmanRequired
            | MailPostRefusal::ReplayConflict => MailOutcome::Rejected,
        },
    }
}
