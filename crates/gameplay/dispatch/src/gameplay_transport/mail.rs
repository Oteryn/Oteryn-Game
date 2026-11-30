//! Composition for MAIL_V1 through the same admitted command dispatch boundary.

pub(super) mod royal_placements;
#[path = "mail_text.rs"]
mod text;

use royal_placements::ROYAL_MAILBOX_PLACEMENTS;

use super::item_move::{LoopMoveRefusal, LoopMoveResult};
use super::{ComposedFreshAdmission, connection::AdmittedSession, item_view::ItemKey};
use crate::content::item_ref::ItemDefinitionIndex;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::map::overlay::TilePos;
use oteryn_gameplay_durability::durability::mail::{
    MailPostOutcome, MailPostRefusal, MailPostTarget, MailQuestRequirement,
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
    if let Ok(MailIntent::WriteText { text, .. }) = decode_intent(payload) {
        return text::execute(owner, actor, admitted, command_id, item, text).await;
    }
    let (
        Some(fence),
        Ok(MailIntent::Post { .. }),
        Some(ItemKey::Instance(item)),
        Some(ItemKey::MapBase { placement_key, .. }),
    ) = (admitted.item_fence, decode_intent(payload), item, mailbox)
    else {
        return Some(MailOutcome::Rejected);
    };
    let Some(target) = mailbox_reach(owner, actor, admitted.game_session_id, placement_key).await
    else {
        return Some(MailOutcome::Rejected);
    };
    match owner
        .root
        .post_admitted_mail_with_target(
            owner.character,
            owner.holder,
            fence,
            command_id,
            item,
            target,
        )
        .await
    {
        Ok(outcome) => Some(wire_post_outcome(outcome)),
        Err(_) => None,
    }
}

/// Canary 52550d5e `data/items/items.xml` `type="mailbox"`: 3501 (L10952), 3508 (L10991),
/// 23399 (L45964), 23400 (L45971), 23401 (L45978) and 23402 (L45985).
const MAILBOX_KEYS: [&str; 6] = [
    "oteryn:item.tibia.i3501",
    "oteryn:item.tibia.i3508",
    "oteryn:item.tibia.i23399",
    "oteryn:item.tibia.i23400",
    "oteryn:item.tibia.i23401",
    "oteryn:item.tibia.i23402",
];

/// A carried letter or parcel moved onto a mailbox tile posts it, as Canary `Tile::addThing`
/// hands the thing to the tile's mailbox (`tile.cpp:1695`) and `Mailbox::sendItem` moves it into
/// the recipient's Inbox (`mailbox.cpp:74`). `None` for an item that is no unstamped letter or
/// parcel in the sender's custody: that move drops it on the tile as any other move does.
pub(super) async fn post_moved(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterItemFence,
    command_id: u64,
    item: [u8; 16],
    mailbox: MailPostTarget,
) -> Option<LoopMoveResult> {
    match owner
        .root
        .post_admitted_mail_with_target(
            owner.character,
            owner.holder,
            fence,
            command_id,
            item,
            mailbox,
        )
        .await
    {
        Ok(MailPostOutcome::Posted | MailPostOutcome::AlreadyPosted) => {
            Some(LoopMoveResult::Committed)
        }
        Ok(MailPostOutcome::Refused(MailPostRefusal::NotMailable)) => None,
        Ok(MailPostOutcome::Refused(_)) => Some(LoopMoveResult::Refused(LoopMoveRefusal::Rejected)),
        Err(_) => Some(LoopMoveResult::Unknown),
    }
}

/// The posted-to map entry must be an unhidden authored mailbox next to the living actor, on
/// its floor: the reach every other map destination of an item move has (`loop_move` in_reach).
/// Canary posts on any move into a mailbox (`mailbox.cpp:18`), so its throw range of 15 and line
/// of sight (`game.cpp:2221`) would also admit a farther mailbox; Oteryn keeps its move reach.
async fn mailbox_reach(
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
    let reachable = i64::from(at.at.floor) == i64::from(pos.floor)
        && (i64::from(at.at.x) - i64::from(pos.x)).abs() <= 1
        && (i64::from(at.at.y) - i64::from(pos.y)).abs() <= 1;
    if reachable
        && let Some((_, definition)) =
            mailboxes(at.map, index, pos).find(|(entry, _)| *entry == ordinal)
    {
        return Some(mailbox_target(placement_key, definition));
    }
    Some(MailPostTarget::ReplayOnly(placement_key))
}

pub(super) const ARCHPOSTMAN: MailQuestRequirement = MailQuestRequirement {
    quest: "oteryn:quest.the_postman_missions_quest",
    track: "oteryn:quest-progress/quest/u7_24/the_postman_missions/rank",
    minimum: 5,
};

fn mailbox_target(key: u64, definition: &str) -> MailPostTarget {
    if let Some((pos, ordinal)) = crate::map::view::placement_of(key)
        && ROYAL_MAILBOX_PLACEMENTS.contains(&(pos.x, pos.y, pos.floor, ordinal, definition))
    {
        return MailPostTarget::QuestRestricted(key, ARCHPOSTMAN);
    }
    MailPostTarget::Reachable(key)
}

/// The placement key of the mailbox a move onto `pos` posts into: the topmost unhidden one,
/// as Canary `Tile::getMailbox` (`tile.cpp:298`) takes the last mailbox of the tile.
pub(super) fn mailbox_at(
    map: &crate::map::boot::BundleMap,
    index: &ItemDefinitionIndex,
    pos: TilePos,
) -> Option<MailPostTarget> {
    let (ordinal, definition) = mailboxes(map, index, pos).last()?;
    let key = crate::map::view::placement_key(pos, ordinal)?;
    Some(mailbox_target(key, definition))
}

/// Unhidden top-level mailbox ordinals and their admitted definitions, in stack order.
fn mailboxes<'a>(
    map: &'a crate::map::boot::BundleMap,
    index: &'a ItemDefinitionIndex,
    pos: TilePos,
) -> impl Iterator<Item = (u8, &'a str)> {
    use crate::map::view::MapFacts;
    let tile = map.overlay.base().tile(pos.x, pos.y, pos.floor);
    let overlay = map.overlay.tile(pos);
    tile.into_iter()
        .flat_map(|tile| tile.ids().iter().zip(tile.depths()))
        .filter(|(_, depth)| **depth == 0)
        .enumerate()
        .filter_map(move |(ordinal, (id, _))| {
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
            let (definition, _) = index.definition_at(reference)?;
            MAILBOX_KEYS
                .contains(&definition)
                .then_some((ordinal, definition))
        })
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
            | MailPostRefusal::MailboxQuestRequired
            | MailPostRefusal::ReplayConflict => MailOutcome::Rejected,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_protocol_oteryn::mail::{MailWireError, encode_intent};

    #[test]
    fn royal_mailbox_rule_is_placement_specific() -> Result<(), &'static str> {
        let (x, y, floor, ordinal, definition) = ROYAL_MAILBOX_PLACEMENTS[0];
        let pos = TilePos { x, y, floor };
        let key = crate::map::view::placement_key(pos, ordinal).ok_or("placement")?;
        let neighbor = crate::map::view::placement_key(TilePos { x: x - 1, ..pos }, ordinal)
            .ok_or("neighbor")?;
        let other_entry = crate::map::view::placement_key(pos, ordinal + 1).ok_or("other entry")?;
        assert_eq!(
            mailbox_target(key, definition),
            MailPostTarget::QuestRestricted(key, ARCHPOSTMAN)
        );
        assert_eq!(
            mailbox_target(neighbor, definition),
            MailPostTarget::Reachable(neighbor)
        );
        assert_eq!(
            mailbox_target(other_entry, definition),
            MailPostTarget::Reachable(other_entry)
        );
        assert_eq!(
            mailbox_target(key, "oteryn:item.tibia.i23400"),
            MailPostTarget::Reachable(key)
        );
        Ok(())
    }

    #[test]
    fn royal_mailbox_rule_matches_kevin_promotion() -> Result<(), Box<dyn std::error::Error>> {
        let program: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/dialogues/quest-rules-supplemental/postman.json"
        ))?;
        let promotion = program["rules"]
            .as_array()
            .ok_or("postman rules")?
            .iter()
            .find(|rule| rule["key"] == "oteryn:quest-npc/postman/kevin/rank_5")
            .ok_or("Archpostman promotion")?;
        assert_eq!(promotion["quest"], ARCHPOSTMAN.quest);
        assert_eq!(promotion["completes"], true);
        assert!(
            promotion["effects"]
                .as_array()
                .ok_or("promotion effects")?
                .iter()
                .any(|effect| {
                    effect["kind"] == "set"
                        && effect["track"] == ARCHPOSTMAN.track
                        && effect["value"] == ARCHPOSTMAN.minimum
                })
        );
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
                MailPostOutcome::Refused(MailPostRefusal::MailboxQuestRequired),
                MailOutcome::Rejected,
            ),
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
