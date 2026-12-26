#![allow(clippy::expect_used)]
use super::*;
use crate::foundation::{ChannelId, ConnectionGeneration, GameSessionId, WorldId};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU32, Ordering};

const OWNER: u8 = 20;
const NOW: i64 = 1_800_000_000_000;

fn id(seed: u8) -> [u8; 16] {
    let mut id = [0; 16];
    (id[0], id[6], id[8], id[15]) = (1, 0x70, 0x80, seed);
    id
}

/// Every call makes another id, as in production.
fn new_id() -> Option<[u8; 16]> {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let mut made = id(0);
    made[0] = 2;
    made[10..14].copy_from_slice(&NEXT.fetch_add(1, Ordering::Relaxed).to_be_bytes());
    Some(made)
}

fn no_id() -> Option<[u8; 16]> {
    None
}

fn definition(key: &str) -> TypedDefinitionRef {
    TypedDefinitionRef {
        family: "Item".into(),
        production_key: key.into(),
        revision_ref: "r1".into(),
    }
}

fn scope(channel: u8) -> RuntimeScopeRefV1 {
    RuntimeScopeRefV1::channel(
        WorldId::decode(&id(1)).expect("world"),
        ChannelId::decode(&id(channel)).expect("channel"),
    )
}

fn generation() -> ScopeOwnershipGeneration {
    ScopeOwnershipGeneration::new(1).expect("generation")
}

fn cause(actor: u32, purpose: &str, draw: u32) -> ItemMintCause {
    let table = definition("fixture:table");
    ItemMintCause::for_test_scope(
        scope(2),
        generation(),
        actor,
        1,
        table,
        purpose.into(),
        draw,
    )
}

fn body() -> ItemMintRequest {
    ItemMintRequest {
        cause: cause(7, CORPSE_MATERIALIZATION_PURPOSE_KEY, 0),
        item: definition("fixture:body"),
        quantity: 1,
        ground: GroundPlacement {
            spatial_position: vec![1, 2, 3],
            corpse_ref: id(3).to_vec(),
            map_revision: "map-1".into(),
            content_revision: "content-1".into(),
            native_room_placement_context: id(6).to_vec(),
        },
        content_revision: "content-1".into(),
        ruleset_revision: "ruleset-1".into(),
        sim_revision: "sim-1".into(),
    }
}

/// Item `key` of the same death at place `ordinal` of `parent`.
fn loot(key: &str, parent: [u8; 16], ordinal: u32) -> CorpseLootMintRequest {
    CorpseLootMintRequest {
        cause: cause(7, "fixture:loot", ordinal),
        item: definition(key),
        quantity: ordinal,
        placement: CorpseContainerPlacement {
            corpse_item_instance_id: parent,
            placement_ordinal: ordinal,
            fluid_subtype: None,
        },
        content_revision: "content-1".into(),
        ruleset_revision: "ruleset-1".into(),
        sim_revision: "sim-1".into(),
    }
}

const fn room() -> KillCorpseRoom {
    KillCorpseRoom {
        corpses: 0,
        on_cell: 0,
        occurred_at_unix_ms: NOW,
        tuple: SelectedType2Tuple::FOR_TEST,
        stages: None,
    }
}

fn character(seed: u8) -> CharacterId {
    CharacterId::from_bytes(id(seed)).expect("a Character")
}

fn new_corpse() -> PlannedKillCorpse {
    PlannedKillCorpse::new(body(), character(OWNER), room(), new_id).expect("a corpse")
}

fn fence(owner: u8, channel: u8) -> CurrentCharacterItemFence {
    CurrentCharacterItemFence {
        character_id: character(owner),
        game_session_id: GameSessionId::decode(&id(30)).expect("session"),
        connection_generation: ConnectionGeneration::new(1).expect("connection"),
        character_lease_generation: 1,
        runtime_scope: scope(channel),
        scope_ownership_generation: generation(),
    }
}

/// Room is left for the writers that commit by themselves, and what is unsaved takes its place.
#[test]
fn a_corpse_is_shown_early_only_where_its_save_surely_has_room() {
    let of = |corpses, on_cell| KillCorpseRoom {
        corpses,
        on_cell,
        ..room()
    };
    let unsaved = |corpses, on_cell| UnsavedRoots { corpses, on_cell };
    let (most, on_cell) = (EARLY_CORPSES_PER_SCOPE, EARLY_CELL_ROOTS);
    assert!(of(0, 0).fits(UnsavedRoots::default()));
    assert!(of(most - 1, on_cell - 1).fits(UnsavedRoots::default()));
    assert!(!of(most, 0).fits(UnsavedRoots::default()));
    assert!(!of(0, on_cell).fits(UnsavedRoots::default()));
    assert!(of(most - 3, 0).fits(unsaved(2, 0)));
    assert!(!of(most - 3, 0).fits(unsaved(3, 0)));
    assert!(of(0, on_cell - 3).fits(unsaved(2, 2)));
    assert!(!of(0, on_cell - 3).fits(unsaved(3, 3)));
    assert!(!of(usize::MAX, 0).fits(unsaved(1, 0)), "no overflow");
    let places = i64::try_from(most).expect("few");
    assert!(places < COMBAT01_CORPSES_PER_SCOPE_MAX && on_cell < GROUND_CELL_ROOT_LIMIT);
    let registered = crate::foundation::owner_timer::COMBAT01_CORPSES_PER_SCOPE;
    assert_eq!(
        i64::try_from(registered).ok(),
        Some(COMBAT01_CORPSES_PER_SCOPE_MAX)
    );
    let store = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../apps/game-server/migrations/5273_corpse_ground_room.sql"
    ));
    assert!(store.contains(&format!("SELECT {registered}::bigint")));
}

/// A corpse may lie in memory alone when its time is known, however full the scope is: it takes a
/// place there only when somebody touches it.
#[test]
fn only_a_corpse_that_decays_by_time_lies_in_memory_alone() {
    let item = definition("oteryn:item.tibia.i10");
    let stages = |chain, durations| corpse_stages(&item, chain, durations);
    let named = |key: &str, millis| CorpseStage {
        definition: definition(key),
        ends: Duration::from_millis(millis),
    };
    let one = |millis| vec![named("oteryn:item.tibia.i10", millis)];
    assert_eq!(stages(None, None).as_deref(), Some(&*one(60_000)));
    assert_eq!(stages(None, Some(&[5, 7])).as_deref(), Some(&*one(12)));
    assert_eq!(
        stages(Some(&[10, 11]), Some(&[5, 7])).as_deref(),
        Some(
            &[
                named("oteryn:item.tibia.i10", 5),
                named("oteryn:item.tibia.i11", 12)
            ][..]
        )
    );
    assert_eq!(stages(None, Some(&[5, 0])), None, "it never decays");
    assert_eq!(stages(None, Some(&[])), None);
    assert_eq!(stages(None, Some(&[-1, 5])), None);
    assert_eq!(stages(Some(&[10]), None), None);
    assert_eq!(stages(Some(&[10]), Some(&[5, 7])), None);
    assert_eq!(stages(Some(&[11]), Some(&[5])), None, "another corpse");

    let lying = |stages, on_cell| KillCorpseRoom {
        corpses: usize::MAX,
        on_cell,
        stages,
        ..room()
    };
    let known = stages(None, None);
    assert_eq!(lying(None, 0).from_memory(0), None);
    assert_eq!(lying(known.clone(), 0).from_memory(0), known);
    assert_eq!(lying(known.clone(), EARLY_CELL_ROOTS).from_memory(0), None);
    assert_eq!(lying(known, 0).from_memory(EARLY_CELL_ROOTS), None);
}

/// The entry names the corpse and every item in it, so everything that is done with one of them
/// hangs on this entry. No id is made twice.
#[test]
fn every_item_of_a_corpse_has_its_id_once_and_hangs_on_its_entry() {
    let mut planned = new_corpse();
    let corpse = planned.corpse().item_instance_id;
    let sword = planned.add(loot("sword", corpse, 1)).expect("sword");
    let coins = planned.add(loot("coins", corpse, 2)).expect("coins");
    let minted = planned.entries();
    assert_eq!(
        minted
            .iter()
            .map(|mint| mint.item_instance_id)
            .collect::<Vec<_>>(),
        [sword, coins]
    );
    let all = || std::iter::once(planned.corpse()).chain(minted.iter().cloned());
    let ids: BTreeSet<_> = all()
        .flat_map(|mint| [mint.transaction_id, mint.event_id, mint.item_instance_id])
        .collect();
    assert_eq!(ids.len(), 9);
    assert!(all().all(|mint| mint.occurred_at_unix_ms == NOW));
    let transaction = planned.corpse().transaction_id;

    let lane = SpellLane::for_scope(scope(2));
    let entry = planned
        .into_queued(&fence(OWNER, 2), lane)
        .expect("an entry");
    assert_eq!(entry.id, transaction);
    assert_eq!(entry.touches, [corpse, sword, coins]);
    assert_eq!(entry.keys, entry.touches);
    assert!(entry.lane.is_some(), "the Ground is written under its lane");
    assert!(entry.beside, "it changes nothing that a player carries");
    let shown = entry.corpse.expect("everybody sees it");
    assert_eq!(shown.cell, [1, 2, 3]);
    let lying: Vec<_> = shown
        .copy
        .entries
        .iter()
        .map(|entry| {
            let item = &entry.item;
            (
                entry.placement_ordinal,
                item.item_instance_id,
                item.quantity,
            )
        })
        .collect();
    assert_eq!(lying, [(1, sword, 1), (2, coins, 2)]);
    assert_eq!(shown.copy.corpse, corpse);
    assert!(shown.copy.is_plain_for(character(OWNER), false));
    assert!(!shown.copy.is_plain_for(character(21), false));
    assert!(shown.copy.is_plain_for(character(21), true));
}

/// A bag with something in it and a filled flask are left to their own transactions, as after a
/// read of the stored corpse. What lies in the bag is no entry of the corpse.
#[test]
fn a_filled_container_is_not_looted_from_the_new_copy() {
    let mut planned = new_corpse();
    let corpse = planned.corpse().item_instance_id;
    let bag = planned.add(loot("bag", corpse, 1)).expect("bag");
    planned.add(loot("gem", bag, 1)).expect("in the bag");
    let mut flask = loot("flask", corpse, 2);
    flask.placement.fluid_subtype = Some(5);
    let flask = planned.add(flask).expect("flask");
    let copy = planned.copy();
    let entry = |instance, key: &str, ordinal: u32| BackpackEntry {
        item: InventoryItem {
            item_instance_id: instance,
            definition: definition(key),
            quantity: ordinal,
        },
        placement_ordinal: u64::from(ordinal),
    };
    let expected = CorpseCopy::minted(
        corpse,
        id(OWNER),
        vec![entry(bag, "bag", 1), entry(flask, "flask", 2)],
        vec![bag, flask],
    );
    assert_eq!(copy, expected);
    assert!(!copy.is_plain_for(character(OWNER), true));
}

/// Whatever the save would refuse is refused before anybody sees the corpse.
#[test]
fn a_corpse_that_cannot_be_saved_is_never_shown() {
    let lane = || SpellLane::for_scope(scope(2));
    let refused = |planned: PlannedKillCorpse, owner, channel| {
        planned.into_queued(&fence(owner, channel), lane()).is_err()
    };
    assert!(refused(new_corpse(), 21, 2), "another player");
    assert!(refused(new_corpse(), OWNER, 3), "another Channel");
    assert!(!refused(new_corpse(), OWNER, 2));

    let mut unknown_parent = new_corpse();
    unknown_parent.add(loot("gem", id(90), 1)).expect("planned");
    assert!(refused(unknown_parent, OWNER, 2));

    let mut other_death = new_corpse();
    let corpse = other_death.corpse().item_instance_id;
    let mut stray = loot("gem", corpse, 1);
    stray.cause = cause(8, "fixture:loot", 1);
    other_death.add(stray).expect("planned");
    assert!(refused(other_death, OWNER, 2));

    let mut no_corpse = body();
    no_corpse.cause = cause(7, "fixture:drop", 1);
    let no_corpse = PlannedKillCorpse::new(no_corpse, character(OWNER), room(), new_id);
    assert!(refused(no_corpse.expect("planned"), OWNER, 2));

    assert!(PlannedKillCorpse::new(body(), character(OWNER), room(), no_id).is_err());
}
