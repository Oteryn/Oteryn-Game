//! Current NPC identity, conversation and range shared by Bank and Premium services.
use oteryn_gameplay_dispatch_core::npccmd_seam::NpcConversationView;
use oteryn_gameplay_durability::durability::house_hireling;
use oteryn_gameplay_entities::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_protocol_oteryn::npc_service::{NpcTalkIntent, TALK_RANGE_TILES};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

pub fn current_npc(
    chat: &dyn NpcConversationView,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    intent: &NpcTalkIntent,
) -> Option<(u64, u64, String)> {
    let npc = npc_in_talk_range(runtime, actor, session, intent.npc_actor)?;
    if chat.engaged(session) != Some(npc.actor) {
        return None;
    }
    let book = chat.npc_talk()?;
    let key = npc.key.as_str();
    if book.get(key).is_none()
        && !key.starts_with("oteryn:npc.hireling-bank:")
        && house_hireling::npc_identity(key).is_none()
    {
        return None;
    }
    Some((
        book.catalogue_revision(),
        chat.npc_conversation_generation(session)?,
        key.to_owned(),
    ))
}

#[derive(Clone, Copy)]
pub struct Position {
    pub x: i32,
    pub y: i32,
    pub floor: i16,
}
pub struct LiveNpc {
    pub actor: ExactActorRef,
    pub position: Position,
    pub key: String,
}

pub fn speaker_position(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
) -> Option<Position> {
    if let Ok(state) = runtime.house_actor_state(actor, session) {
        return Some(Position {
            x: state.position.x,
            y: state.position.y,
            floor: state.position.floor,
        });
    }
    runtime
        .visible_entities()
        .players
        .into_iter()
        .find(|entry| entry.actor == actor)
        .map(|entry| Position {
            x: entry.position.x,
            y: entry.position.y,
            floor: entry.position.floor,
        })
}

pub fn npc_in_talk_range(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    named: EntityRef,
) -> Option<LiveNpc> {
    let speaker = speaker_position(runtime, actor, session)?;
    let npc = live_npc(runtime, actor, session, named)?;
    (speaker.floor == npc.position.floor
        && speaker.x.abs_diff(npc.position.x) <= TALK_RANGE_TILES
        && speaker.y.abs_diff(npc.position.y) <= TALK_RANGE_TILES)
        .then_some(npc)
}

pub fn at_placement(
    runtime: &ChannelRuntimeV1,
    observer: ExactActorRef,
    session: GameSessionId,
    named: EntityRef,
    (x, y, floor): (u16, u16, i8),
) -> bool {
    // Placements use native -z and live cells use runtime z.
    live_npc(runtime, observer, session, named)
        .and_then(|npc| runtime.npc_placement(npc.actor))
        .is_some_and(|placement| {
            (placement.x, placement.y, placement.floor)
                == (i32::from(x), i32::from(y), -i16::from(floor))
        })
}

/// A House observer sees only its scoped native NPC slots. Channel keys cannot opt into House.
pub fn live_npc(
    runtime: &ChannelRuntimeV1,
    observer: ExactActorRef,
    session: GameSessionId,
    named: EntityRef,
) -> Option<LiveNpc> {
    if runtime.house_actor_state(observer, session).is_ok() {
        let npc = runtime
            .house_hireling_entities(observer, session)
            .ok()?
            .into_iter()
            .find(|npc| {
                npc.actor.placement_identity() == named.identity
                    && npc.actor.actor_local_generation() == named.generation
            })?;
        let key = runtime
            .house_hireling_key(observer, session, npc.actor)?
            .to_owned();
        return Some(LiveNpc {
            actor: npc.actor,
            key,
            position: Position {
                x: npc.position.x,
                y: npc.position.y,
                floor: npc.position.floor,
            },
        });
    }
    let visible = runtime.visible_entities();
    let npc = visible.npcs.into_iter().find(|npc| {
        npc.actor.placement_identity() == named.identity && npc.generation == named.generation
    })?;
    Some(LiveNpc {
        actor: npc.actor,
        key: runtime.npc_key(npc.actor)?.to_owned(),
        position: Position {
            x: npc.position.x,
            y: npc.position.y,
            floor: npc.position.floor,
        },
    })
}
