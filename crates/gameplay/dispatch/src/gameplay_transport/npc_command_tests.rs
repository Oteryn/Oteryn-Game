use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementFacing, NpcPlacement,
    NpcPlacementTable, NpcPlacements,
};
use crate::gameplay_transport::NpcTalkBook;
use crate::gameplay_transport::actor_spell::tests::runtime_with_capacity;
use crate::gameplay_transport::npc_talk::NpcTalkEntry;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

/// A player at the entry tile and an NPC `distance` tiles east of it.
fn fixture(distance: u32) -> (ChannelRuntimeV1, ExactActorRef, GameSessionId, EntityRef) {
    fixture_for(distance, "oteryn:npc.alice")
}

fn fixture_for(
    distance: u32,
    key: &str,
) -> (ChannelRuntimeV1, ExactActorRef, GameSessionId, EntityRef) {
    let (mut runtime, actor, session) = runtime_with_capacity(0x71, 3);
    runtime
        .initialize_first_entry_position(actor)
        .expect("position");
    let spot = runtime
        .read_actor_position(actor)
        .expect("position")
        .position();
    let table = NpcPlacementTable {
        npcs: vec![NpcPlacements {
            key: key.to_owned(),
            placements: vec![NpcPlacement {
                floor: -i8::try_from(spot.floor).expect("floor"),
                y: u16::try_from(spot.y).expect("y"),
                x: u16::try_from(spot.x + i32::try_from(distance).expect("distance")).expect("x"),
                direction: MovementFacing::South,
            }],
        }],
    };
    runtime.place_npcs(&table, |_| true, true).expect("placed");
    let npc = runtime.visible_entities().npcs[0];
    let reference = EntityRef {
        identity: npc.actor.placement_identity(),
        generation: npc.generation,
    };
    (runtime, actor, session, reference)
}

fn book() -> NpcTalkBook {
    NpcTalkBook::default().with(
        "oteryn:npc.alice",
        NpcTalkEntry::new("Alice", Some("Alice buys and sells goods.")),
    )
}

#[test]
fn runtime_item_look_names_a_visible_npc_and_refuses_stale_or_out_of_view_targets() {
    use crate::gameplay_transport::item_look::{RuntimeLook, runtime_look_creature};
    use oteryn_protocol_oteryn::item_look::{ItemLookRefusal, ItemLookResult};
    let (mut runtime, actor, _, npc) = fixture(2);
    let npcs = book();
    let looked = runtime_look_creature(&mut runtime, Some(&npcs), actor, npc)
        .expect("a visible NPC can be examined");
    assert!(
        matches!(looked, RuntimeLook::Text(ItemLookResult::Text(text)) if text == "You see Alice.")
    );
    assert!(matches!(
        runtime_look_creature(
            &mut runtime,
            Some(&npcs),
            actor,
            EntityRef {
                generation: npc.generation + 1,
                ..npc
            }
        ),
        Err(ItemLookRefusal::NotVisible)
    ));
    let (mut runtime, actor, _, npc) = fixture(10);
    assert!(matches!(
        runtime_look_creature(&mut runtime, Some(&npcs), actor, npc),
        Err(ItemLookRefusal::NotVisible)
    ));
}
