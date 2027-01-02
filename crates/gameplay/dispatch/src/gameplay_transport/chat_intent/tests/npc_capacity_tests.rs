//! `NPC0-RL-05`: what the local talk does with an NPC that serves as many customers as it can.
use super::*;
use crate::foundation::{MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements};
use oteryn_protocol_oteryn::npc_service::MAX_OPEN_CONVERSATIONS_PER_NPC;

#[test]
fn a_full_npc_ignores_a_local_greeting_until_a_customer_says_farewell() {
    let (mut runtime, chat, first, second) = two_players(0);
    let spot = runtime
        .read_actor_position(first.0)
        .expect("position")
        .position();
    let table = NpcPlacementTable {
        npcs: vec![NpcPlacements {
            key: "oteryn:npc.alice".to_owned(),
            placements: vec![NpcPlacement {
                floor: -i8::try_from(spot.floor).expect("floor"),
                y: u16::try_from(spot.y).expect("y"),
                x: u16::try_from(spot.x + 2).expect("x"),
                direction: MovementFacing::South,
            }],
        }],
    };
    runtime.place_npcs(&table, |_| true, true).expect("placed");
    let npc = runtime.visible_entities().npcs[0].actor;
    chat.install_npc_talk(Arc::new(NpcTalkBook::default().with(
        "oteryn:npc.alice",
        NpcTalkEntry::new("Alice", Some("Alice buys and sells goods.")),
    )));
    chat.set_npc_service(first.1);
    chat.set_npc_service(second.1);
    let said = |who, text: &str| {
        assert_eq!(
            speak(&chat, &runtime, who, &say(text), BASE),
            result(ChatDisposition::Ok)
        );
    };

    said(second, "hello");
    assert_eq!(chat.engaged(second.1), Some(npc));
    for tag in (0x80..).take(MAX_OPEN_CONVERSATIONS_PER_NPC as usize - 1) {
        chat.admit(session_of(tag), "Customer", BASE);
        chat.converse(session_of(tag), |engaged| *engaged = Some(npc))
            .expect("the NPC still has room");
    }
    chat.drain(first.1);

    // The line itself is heard; the NPC does not answer it.
    said(first, "hello");
    let own_line = ("Aela".to_owned(), "hello".to_owned());
    assert_eq!(texts(chat.drain(first.1)), std::slice::from_ref(&own_line));
    assert_eq!(chat.engaged(first.1), None);

    said(second, "bye");
    assert_eq!(chat.engaged(second.1), None);
    chat.drain(first.1);
    said(first, "hello");
    assert_eq!(
        texts(chat.drain(first.1)),
        [
            own_line,
            ("Alice".to_owned(), "Greetings, I am Alice.".to_owned())
        ]
    );
    assert_eq!(chat.engaged(first.1), Some(npc));
}
