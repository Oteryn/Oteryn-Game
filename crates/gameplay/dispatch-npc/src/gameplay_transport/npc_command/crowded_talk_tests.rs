//! `NPC0-RL-05`: a targeted greeting to an NPC that serves as many customers as it can.
use super::*;
use oteryn_protocol_oteryn::npc_service::MAX_OPEN_CONVERSATIONS_PER_NPC;

fn customer(tag: u8) -> GameSessionId {
    GameSessionId::decode(&[
        0x01, 0x90, 0, 0, 0, tag, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag,
    ])
    .expect("session")
}

#[test]
fn a_full_npc_refuses_a_targeted_greeting_and_the_prior_conversation_stays_open() {
    let (mut runtime, actor, session) = runtime_with_capacity(0x71, 3);
    runtime
        .initialize_first_entry_position(actor)
        .expect("position");
    let spot = runtime
        .read_actor_position(actor)
        .expect("position")
        .position();
    let placed = |key: &str, east: i32| NpcPlacements {
        key: key.to_owned(),
        placements: vec![NpcPlacement {
            floor: -i8::try_from(spot.floor).expect("floor"),
            y: u16::try_from(spot.y).expect("y"),
            x: u16::try_from(spot.x + east).expect("x"),
            direction: MovementFacing::South,
        }],
    };
    let table = NpcPlacementTable {
        npcs: vec![placed("oteryn:npc.alice", 1), placed("oteryn:npc.bob", 2)],
    };
    runtime.place_npcs(&table, |_| true, true).expect("placed");
    let npc = |key: &str| {
        let npc = runtime
            .visible_entities()
            .npcs
            .into_iter()
            .find(|npc| runtime.npc_key(npc.actor) == Some(key))
            .expect("placed NPC");
        let reference = EntityRef {
            identity: npc.actor.placement_identity(),
            generation: npc.generation,
        };
        (npc.actor, reference)
    };
    let (full, full_ref) = npc("oteryn:npc.alice");
    let (prior, prior_ref) = npc("oteryn:npc.bob");
    let chat = chat_with(
        session,
        Arc::new(book().with(
            "oteryn:npc.bob",
            NpcTalkEntry::new("Bob", Some("Bob sells ropes.")),
        )),
    );
    let conversations = NpcConversations::default();
    let greet = |reference, now| {
        conversations.talk(
            &chat,
            &runtime,
            actor,
            session,
            &intent(reference, "hi"),
            at(now),
        )
    };
    assert_eq!(greet(prior_ref, BASE).disposition, NpcIntentDisposition::Ok);
    assert_eq!(chat.engaged(session), Some(prior));
    for tag in (0x80..).take(MAX_OPEN_CONVERSATIONS_PER_NPC as usize) {
        chat.admit(customer(tag), "Customer", at(BASE));
        chat.converse(customer(tag), |engaged| *engaged = Some(full))
            .expect("the NPC still has room");
    }

    let refused = greet(full_ref, BASE + RATE_WINDOW_MICROS);
    assert_eq!(refused.disposition, NpcIntentDisposition::Rejected);
    assert!(refused.conversation.is_none());
    assert_eq!(chat.engaged(session), Some(prior));

    // One customer leaves, and the same greeting is served.
    chat.converse(customer(0x80), |engaged| *engaged = None)
        .expect("customer");
    assert_eq!(
        greet(full_ref, BASE + 2 * RATE_WINDOW_MICROS).disposition,
        NpcIntentDisposition::Ok
    );
    assert_eq!(chat.engaged(session), Some(full));
}
