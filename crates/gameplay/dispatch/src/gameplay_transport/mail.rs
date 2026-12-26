//! Composition for MAIL_V1 through the same admitted command dispatch boundary.

#[path = "mail_text.rs"]
mod text;
#[cfg(test)]
pub(super) use text::MAIL_TEXT_CHECKOUT_BARRIER;

use super::item_move::{LoopMoveRefusal, LoopMoveResult};
use super::session_ingress::ItemMutationReceipt;
use super::{ComposedFreshAdmission, connection::AdmittedSession, item_view::ItemKey};
use crate::content::item_ref::ItemDefinitionIndex;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{CommandId, CommandRef, ExactActorRef, GameSessionId};
use crate::map::overlay::TilePos;
use oteryn_gameplay_durability::durability::mail::{
    MailPostOutcome, MailPostRefusal, MailPostReplay, MailPostTarget,
};
use oteryn_protocol_oteryn::mail::{MailIntent, MailOutcome, decode_intent};
use oteryn_protocol_oteryn::world_map::MapDefinition;

macro_rules! authority_methods {
    () => {
        fn mail_command(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _command_id: u64,
            _payload: &[u8],
            _item: Option<$crate::gameplay_transport::item_view::ItemKey>,
            _mailbox: Option<$crate::gameplay_transport::item_view::ItemKey>,
        ) -> impl std::future::Future<Output = Option<oteryn_protocol_oteryn::mail::MailOutcome>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn mail_command(
            &self,
            actor: $crate::foundation::ExactActorRef,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            command_id: u64,
            payload: &[u8],
            item: Option<$crate::gameplay_transport::item_view::ItemKey>,
            mailbox: Option<$crate::gameplay_transport::item_view::ItemKey>,
        ) -> Option<oteryn_protocol_oteryn::mail::MailOutcome> {
            $crate::gameplay_transport::mail::execute(
                self, actor, admitted, command_id, payload, item, mailbox,
            )
            .await
        }
    };
}
pub(super) use composed_methods;

pub(super) enum Receipt {
    Post { item: [u8; 16], mailbox: u64 },
    Text(crate::durability::item_text::FrozenItemTextWriteBinding),
}

pub(super) fn retain_receipt(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterItemFence,
    command: CommandRef,
    receipt: Receipt,
) {
    owner.states.command_ingress.set_use_receipt(
        command,
        Some(super::session_ingress::UseReceipt::Mail(
            fence,
            std::sync::Arc::new(receipt),
        )),
    );
}

pub(super) async fn recover(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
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
        .states
        .command_ingress
        .complete_reconciled(command, false, &[outcome as u8])
}

fn failed_write(error: crate::durability::DurabilityError) -> Option<MailOutcome> {
    use crate::durability::DurabilityError;
    if let Some(busy) = super::checkout_outcome(&error) {
        super::park_command(busy);
        return None;
    }
    match error {
        DurabilityError::CommitTransactionTimeout | DurabilityError::CommitRejected => {
            Some(MailOutcome::Rejected)
        }
        error => {
            if !super::command_write::record_use_error(&error) {
                super::command_write::record_read_failed();
            }
            None
        }
    }
}

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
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
    #[cfg(test)]
    let write = super::command_write::test_use_writer(write);
    match write.await {
        Ok(outcome) => Some(wire_post_outcome(outcome)),
        Err(error) => failed_write(error),
    }
}

/// Canary 52550d5e `data/items/items.xml` `type="mailbox"`: 3501 (L10952), 3508 (L10991),
/// 23399 (L45964), 23400 (L45971), 23401 (L45978) and 23402 (L45985).

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Mailboxes {
    keys: [String; 6],
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static MAILBOXES: std::sync::LazyLock<Mailboxes> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../../content/items/mailboxes.json"))
        .expect("invalid embedded items/mailboxes.json")
});

#[cfg(test)]
#[test]
fn loads_mailboxes() {
    assert!(MAILBOXES.keys.iter().all(|key| !key.is_empty()));
}

// Tibia Fandom /wiki/Mailbox, Royal Mailboxes (locked). The World placement
// regions identify the mailbox tiles at the listed pins and landmarks.
// Ordinary boxes share the same appearances, so access is a placement property.
const ROYAL_MAILBOX_JSON: &str = include_str!("../../../../../content/quests/royal-mailboxes.json");

#[derive(serde::Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(deny_unknown_fields)]
struct RoyalMailboxes {
    schema: u8,
    tiles: Vec<RoyalMailbox>,
}

#[derive(serde::Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(deny_unknown_fields)]
struct RoyalMailbox {
    x: u16,
    y: u16,
    floor: i8,
    landmark: String,
}

fn parse_royal_mailboxes(text: &str) -> Result<RoyalMailboxes, String> {
    let doc: RoyalMailboxes = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if doc.schema != 1 || doc.tiles.is_empty() {
        return Err("invalid royal mailbox catalogue".into());
    }
    let mut seen = std::collections::BTreeSet::new();
    for tile in &doc.tiles {
        if !(-15..=0).contains(&tile.floor)
            || tile.landmark.trim().is_empty()
            || !seen.insert((tile.x, tile.y, tile.floor))
        {
            return Err(format!(
                "invalid or duplicate royal mailbox at {}",
                tile.landmark
            ));
        }
    }
    Ok(doc)
}

fn royal_mailboxes() -> Result<&'static RoyalMailboxes, &'static String> {
    static BOXES: std::sync::OnceLock<Result<RoyalMailboxes, String>> = std::sync::OnceLock::new();
    BOXES
        .get_or_init(|| parse_royal_mailboxes(ROYAL_MAILBOX_JSON))
        .as_ref()
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static MAILBOX_MOVE_RESPONSE_WITHHELD: std::cell::Cell<bool>;
}

/// A carried letter or parcel moved onto a mailbox tile posts it, as Canary `Tile::addThing`
/// hands the thing to the tile's mailbox (`tile.cpp:1695`) and `Mailbox::sendItem` moves it into
/// the recipient's Inbox (`mailbox.cpp:74`). `None` for an item that is no unstamped letter or
/// parcel in the sender's custody: that move drops it on the tile as any other move does.
pub(super) async fn post_moved(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterItemFence,
    command: CommandRef,
    item: [u8; 16],
    mailbox: MailPostTarget,
) -> Option<LoopMoveResult> {
    owner.mark_item_mutation(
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
    #[cfg(test)]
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
            owner.mark_item_mutation(command, ItemMutationReceipt::Move);
            None
        }
        Ok(MailPostOutcome::Refused(_)) => Some(LoopMoveResult::Refused(LoopMoveRefusal::Rejected)),
        Err(error) => Some(
            super::checkout_outcome(&error)
                .map_or(LoopMoveResult::Unknown, LoopMoveResult::HolderBusy),
        ),
    }
}

/// The posted-to map entry must be an unhidden authored mailbox next to the living actor, on
/// its floor: the reach every other map destination of an item move has (`loop_move` in_reach).
/// Canary posts on any move into a mailbox (`mailbox.cpp:18`), so its throw range of 15 and line
/// of sight (`game.cpp:2221`) would also admit a farther mailbox; Oteryn keeps its move reach.
async fn mailbox_target(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    placement_key: u64,
) -> Option<MailPostTarget> {
    let (pos, ordinal) = crate::map::view::placement_of(placement_key)?;
    let mut runtime = owner.runtime.lock().await;
    if runtime.player_control_facts(actor, session).is_err()
        || owner.states.spell_states.lock().await.is_dead(actor)
    {
        return None;
    }
    let index = super::item_ref_admission::pinned_index(&runtime, owner.active_generation)?;
    let at = super::bundle_map_position::bundle_map_position(
        &mut runtime,
        owner.movement_cells(),
        actor,
    )?;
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

fn reachable_mailbox(pos: TilePos, key: u64) -> Option<MailPostTarget> {
    // Never treat a locked mailbox as ordinary if its catalogue is invalid.
    let boxes = royal_mailboxes().ok()?;
    if boxes
        .tiles
        .iter()
        .any(|tile| (tile.x, tile.y, tile.floor) == (pos.x, pos.y, pos.floor))
    {
        Some(MailPostTarget::Royal(key))
    } else {
        Some(MailPostTarget::Reachable(key))
    }
}

/// The mailbox a move onto `pos` posts into: the topmost unhidden one,
/// as Canary `Tile::getMailbox` (`tile.cpp:298`) takes the last mailbox of the tile.
pub(super) fn mailbox_at(
    map: &crate::map::boot::BundleMap,
    index: &ItemDefinitionIndex,
    pos: TilePos,
) -> Option<MailPostTarget> {
    let ordinal = mailbox_ordinals(map, index, pos).pop()?;
    let key = crate::map::view::placement_key(pos, ordinal)?;
    reachable_mailbox(pos, key)
}

/// The ordinals of `pos`'s unhidden top-level base entries whose admitted definition is a
/// mailbox, ascending.
fn mailbox_ordinals(
    map: &crate::map::boot::BundleMap,
    index: &ItemDefinitionIndex,
    pos: TilePos,
) -> Vec<u8> {
    use crate::map::view::MapFacts;
    let Some(tile) = map.overlay.base().tile(pos.x, pos.y, pos.floor) else {
        return Vec::new();
    };
    let overlay = map.overlay.tile(pos);
    tile.ids()
        .iter()
        .zip(tile.depths())
        .filter(|(_, depth)| **depth == 0)
        .enumerate()
        .filter_map(|(ordinal, (id, _))| {
            let ordinal = u8::try_from(ordinal).ok()?;
            if overlay
                .as_ref()
                .is_some_and(|overlay| overlay.is_hidden(ordinal))
            {
                return None;
            }
            let MapDefinition::Item(reference) =
                map.facts.base_entry(pos, ordinal, *id)?.definition
            else {
                return None;
            };
            let definition = super::item_look::typed_definition(index, reference)?;
            MAILBOXES
                .keys
                .contains(&definition.production_key)
                .then_some(ordinal)
        })
        .collect()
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
            MailPostRefusal::NotMailable => MailOutcome::NotMailable,
            MailPostRefusal::RecipientInboxFull => MailOutcome::RecipientInboxFull,
            MailPostRefusal::Exhausted => MailOutcome::Exhausted,
            MailPostRefusal::MailboxOutOfReach
            | MailPostRefusal::PostmanRequired
            | MailPostRefusal::ReplayConflict => MailOutcome::Rejected,
        },
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use oteryn_protocol_oteryn::mail::{MailWireError, encode_intent};

    // SHA-256 of the ordered table at 55bc1012, encoded as compact schema 1 JSON.
    #[test]
    fn royal_mailboxes_match_original_table() -> Result<(), String> {
        use sha2::{Digest, Sha256};
        let data = royal_mailboxes().map_err(Clone::clone)?;
        assert_eq!(data.tiles.len(), 17);
        let bytes = serde_json::to_vec(data).map_err(|e| e.to_string())?;
        assert_eq!(
            Sha256::digest(bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
            "b3fe9f897a4a919d4f39f96cf85a0fa0f63e0f1cfa8e8ea0e244b1027ae760fe"
        );
        Ok(())
    }

    #[test]
    fn rejects_duplicate_mailbox_positions_and_invalid_tiles() -> Result<(), serde_json::Error> {
        let original: serde_json::Value = serde_json::from_str(ROYAL_MAILBOX_JSON)?;
        let mut doc = original.clone();
        doc["tiles"][1] = original["tiles"][0].clone();
        doc["tiles"][1]["landmark"] = original["tiles"][1]["landmark"].clone();
        assert!(parse_royal_mailboxes(&doc.to_string()).is_err());
        let mut doc = original.clone();
        doc["tiles"][0]["floor"] = 1.into();
        assert!(parse_royal_mailboxes(&doc.to_string()).is_err());
        let mut doc = original;
        doc["tiles"][0]["extra"] = true.into();
        assert!(parse_royal_mailboxes(&doc.to_string()).is_err());
        Ok(())
    }

    struct Owner(Vec<String>);
    impl MailCommandOwner for Owner {
        fn post(&mut self, item: u64, mailbox: u64) -> MailPostOutcome {
            self.0.push(format!("post:{item}:{mailbox}"));
            MailPostOutcome::Posted
        }
        fn write_text(&mut self, item: u64, text: &str) -> MailOutcome {
            self.0.push(format!("write:{item}:{text}"));
            MailOutcome::TextWritten
        }
    }
    #[test]
    fn every_post_outcome_maps_through_dispatch() -> Result<(), MailWireError> {
        struct ResultOwner(MailPostOutcome);
        impl MailCommandOwner for ResultOwner {
            fn post(&mut self, _: u64, _: u64) -> MailPostOutcome {
                self.0
            }
            fn write_text(&mut self, _: u64, _: &str) -> MailOutcome {
                unreachable!()
            }
        }
        let payload = encode_intent(&MailIntent::Post {
            item_handle: 1,
            mailbox_handle: 2,
        })?;
        for (outcome, expected) in [
            (MailPostOutcome::Posted, MailOutcome::Posted),
            (MailPostOutcome::AlreadyPosted, MailOutcome::Posted),
            (
                MailPostOutcome::Refused(MailPostRefusal::UnknownRecipient),
                MailOutcome::UnknownRecipient,
            ),
            (
                MailPostOutcome::Refused(MailPostRefusal::NotMailable),
                MailOutcome::NotMailable,
            ),
            (
                MailPostOutcome::Refused(MailPostRefusal::RecipientInboxFull),
                MailOutcome::RecipientInboxFull,
            ),
            (
                MailPostOutcome::Refused(MailPostRefusal::Exhausted),
                MailOutcome::Exhausted,
            ),
            (
                MailPostOutcome::Refused(MailPostRefusal::ReplayConflict),
                MailOutcome::Rejected,
            ),
        ] {
            assert_eq!(dispatch_mail(&mut ResultOwner(outcome), &payload), expected);
        }
        Ok(())
    }

    #[test]
    fn composes_both_real_commands_and_refuses_malformed_input() -> Result<(), MailWireError> {
        let mut owner = Owner(Vec::new());
        let post = encode_intent(&MailIntent::Post {
            item_handle: 3,
            mailbox_handle: 4,
        })?;
        let write = encode_intent(&MailIntent::WriteText {
            item_handle: 3,
            text: "Ada".into(),
        })?;
        assert_eq!(dispatch_mail(&mut owner, &post), MailOutcome::Posted);
        assert_eq!(dispatch_mail(&mut owner, &write), MailOutcome::TextWritten);
        assert_eq!(dispatch_mail(&mut owner, &[]), MailOutcome::Rejected);
        assert_eq!(owner.0, ["post:3:4", "write:3:Ada"]);
        Ok(())
    }
}
