#![allow(clippy::expect_used)]
use super::*;
use crate::domain::{CharacterId, CharacterRevision};
use crate::durability::character_build::DurableBuildState;
use crate::durability::character_equipment::{EquipmentSnapshot, RawCastDurableFacts};
use crate::durability::imbuement::EquippedImbuement;
use crate::durability::item_mint::{GroundPlacement, TypedDefinitionRef};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::owner_watch::{
    EnforcementChange, GuildStanding, OrdinarySession, TimerFacts, enforcement_changes,
};
use crate::durability::spell_items_abi::{QualifiedItemDefinition, SpellFieldClass};
use crate::foundation::{ChannelId, CommandId, CommandRef, ConnectionGeneration, WorldId};
use oteryn_protocol_oteryn::guild_emblem::Emblem;

#[path = "caster_reads_tests.rs"]
mod caster_reads_tests;
#[path = "shots_tests.rs"]
mod shots_tests;
#[path = "unsaved_worn_tests.rs"]
mod unsaved_worn_tests;

const OCCURRENCE: [u8; 16] = [3; 16];
const ITEM: [u8; 16] = [4; 16];

fn id(tag: u8) -> [u8; 16] {
    let mut bytes = [tag; 16];
    bytes[6] = 0x70 | (tag & 0x0f);
    bytes[8] = 0x80 | (tag & 0x3f);
    bytes
}

fn session(tag: u8) -> GameSessionId {
    GameSessionId::decode(&id(tag)).expect("session")
}

fn fence(tag: u8, connection: u64) -> CurrentCharacterGameplayFence {
    CurrentCharacterGameplayFence {
        character_id: CharacterId::from_bytes(id(tag)).expect("character"),
        game_session_id: session(tag),
        connection_generation: ConnectionGeneration::new(connection).expect("connection"),
        character_lease_generation: 1,
        runtime_scope: RuntimeScopeRefV1::channel(
            WorldId::decode(&id(0x11)).expect("world"),
            ChannelId::decode(&id(0x12)).expect("channel"),
        ),
        scope_ownership_generation: ScopeOwnershipGeneration::new(1).expect("scope"),
        expected_character_revision: CharacterRevision::new(1).expect("revision"),
    }
}

fn worn(fence: CurrentCharacterItemFence, revision: u64) -> Arc<MovementEquipmentSnapshot> {
    Arc::new(MovementEquipmentSnapshot::for_test(
        fence,
        EquipmentSnapshot {
            character: *fence.character_id.as_bytes(),
            content_digest: [1; 32],
            character_revision: 1,
            revision,
            combat_mode: None,
            items: Vec::new(),
        },
        vec![EquippedImbuement {
            item: ITEM,
            slot: 0,
            category: 9,
            tier: 1,
            remaining_ms: 5_000,
            occurrence: OCCURRENCE,
        }],
    ))
}

fn pvp(fence: CurrentCharacterGameplayFence, revision: u64) -> PvpCopy {
    PvpCopy {
        fence,
        locks: Some(PvpLocks {
            logout: Some(SemanticTimeMicros::from_micros(9)),
            pz: None,
            kill: None,
            revision,
        }),
    }
}

fn access(tag: u8, promoted: bool) -> Arc<AccessCopy> {
    let fence = fence(tag, 1).item_fence();
    Arc::new(AccessCopy {
        facts: RawLifecycleDurableFacts {
            account: id(0x21),
            loyalty_points: 0,
            equipment: worn(fence, 1).equipment().clone(),
            build: DurableBuildState::new("knight", (0, 0), [(10, 0); 7]).expect("build"),
            level: 8,
            fence,
        },
        promoted,
    })
}

fn debit(before_ms: u32, after_ms: u32) -> ImbuementElapsed {
    let text = |bytes| sqlx::types::Uuid::from_bytes(bytes).to_string();
    ImbuementElapsed {
        item: text(ITEM),
        occurrence: text(OCCURRENCE),
        before_ms,
        after_ms,
    }
}

fn watch(standing: OwnerStanding, sessions: Vec<WatchedSession>) -> OwnerWatch {
    OwnerWatch {
        standing,
        publication: Some("1".into()),
        robbed_city: None,
        sessions,
    }
}

/// The stored rows of `tag` as the copies of `filled` hold them.
fn stored(tag: u8) -> WatchedSession {
    let fence = fence(tag, 1);
    WatchedSession {
        session: session(tag),
        ended: false,
        identity: Some((&fence.item_fence()).into()),
        worn: Some(worn(fence.item_fence(), 1).watch_stamp()),
        quiver: Vec::new(),
        proficiency: None,
        talisman: None,
        pvp_revision: Some(1),
        discovery: None,
        promoted: false,
        external_revision: 0,
    }
}

fn prove(copies: &OwnerCopies, sessions: Vec<WatchedSession>) -> bool {
    let round = copies.begin_round();
    copies.settle(&round, &watch(OwnerStanding::Held, sessions))
}

fn fill(copies: &OwnerCopies, tag: u8) {
    let fence = fence(tag, 1);
    let note = copies.note(session(tag));
    copies.install_worn(note, &worn(fence.item_fence(), 1));
    copies.install_pvp(note, pvp(fence, 1));
    copies.install_discovery(
        note,
        Arc::new(DiscoveryCopy {
            fence,
            row: CyclopediaDiscovery::default(),
        }),
    );
}

fn filled(tag: u8) -> OwnerCopies {
    let copies = OwnerCopies::default();
    assert!(!prove(&copies, Vec::new()));
    // The first sight of the session comes before its copies are read.
    let _ = copies.note(session(tag));
    prove(&copies, vec![stored(tag)]);
    fill(&copies, tag);
    assert!(kept(&copies, tag) == (true, true, true));
    copies
}

fn kept(copies: &OwnerCopies, tag: u8) -> (bool, bool, bool) {
    let session = session(tag);
    (
        copies.worn(session).is_some(),
        copies.discovery(session).is_some(),
        copies.pvp(session).is_some(),
    )
}

#[tokio::test(start_paused = true)]
async fn nothing_is_kept_or_held_back_before_the_first_proof() {
    let copies = OwnerCopies::default();
    fill(&copies, 1);
    assert_eq!(kept(&copies, 1), (false, false, false));
    assert!(copies.unmoved(copies.note(session(1))));
    tokio::time::advance(HOLD_AFTER * 2).await;
    assert!(!copies.holds());
}

#[tokio::test(start_paused = true)]
async fn a_proof_that_matches_keeps_every_copy() {
    let copies = filled(1);
    assert!(!prove(&copies, vec![stored(1)]));
    assert_eq!(kept(&copies, 1), (true, true, true));
}

#[tokio::test(start_paused = true)]
async fn each_other_revision_drops_only_its_own_copy() {
    let changed = |change: fn(&mut WatchedSession)| {
        let copies = filled(1);
        let mut row = stored(1);
        change(&mut row);
        prove(&copies, vec![row]);
        kept(&copies, 1)
    };
    assert_eq!(
        changed(|row| row.worn = Some("2".into())),
        (false, true, true)
    );
    assert_eq!(changed(|row| row.worn = None), (false, true, true));
    assert_eq!(
        changed(|row| row.discovery = Some("written".into())),
        (true, false, true)
    );
    assert_eq!(
        changed(|row| row.pvp_revision = Some(2)),
        (true, true, false)
    );
    assert_eq!(changed(|row| row.pvp_revision = None), (true, true, false));
}

#[tokio::test(start_paused = true)]
async fn the_access_facts_outlive_a_command_but_not_a_promotion() {
    let session = session(1);
    let held = |copies: &OwnerCopies| copies.access(session).map(|copy| copy.promoted);
    let copies = filled(1);
    copies.install_access(copies.note(session), &access(1, false));
    // A cast, a potion or a move of the Character: only its other copies are read again.
    copies.drop_part(Whose::Session(session), Part::Commanded);
    assert_eq!(kept(&copies, 1), (false, false, false));
    assert_eq!(held(&copies), Some(false));
    prove(&copies, vec![stored(1)]);
    assert_eq!(held(&copies), Some(false));
    // The purchase drops it whatever its outcome, and a read that began before is refused.
    let late = copies.note(session);
    drop(copies.writing(Whose::Session(session), Part::Access));
    copies.install_access(late, &access(1, false));
    assert_eq!(held(&copies), None);
    // A promotion that no caller named is found by the next proof.
    copies.install_access(copies.note(session), &access(1, false));
    prove(
        &copies,
        vec![WatchedSession {
            promoted: true,
            ..stored(1)
        }],
    );
    assert_eq!(held(&copies), None);
    // Neither another connection nor a writer outside the channel leaves it.
    copies.install_access(copies.note(session), &access(1, true));
    prove(
        &copies,
        vec![WatchedSession {
            promoted: true,
            external_revision: 1,
            ..stored(1)
        }],
    );
    assert_eq!(held(&copies), None);
}

#[tokio::test(start_paused = true)]
async fn another_connection_or_an_inactive_session_drops_everything() {
    let copies = filled(1);
    let mut row = stored(1);
    row.identity = Some((&fence(1, 2).item_fence()).into());
    prove(&copies, vec![row]);
    assert_eq!(kept(&copies, 1), (false, false, false));

    let copies = filled(1);
    let mut row = stored(1);
    row.identity = None;
    prove(&copies, vec![row]);
    assert_eq!(kept(&copies, 1), (false, false, false));
    assert!(!copies.session_ended(session(1)));
}

#[tokio::test(start_paused = true)]
async fn a_raised_external_revision_drops_every_copy_once() {
    let row = |external_revision| WatchedSession {
        external_revision,
        ..armed_row(10)
    };
    let copies = armed(10);
    prove(&copies, vec![row(0)]);
    assert_eq!(swing(&copies), (true, true, true, true));
    prove(&copies, vec![row(5)]);
    assert_eq!(swing(&copies), (false, false, false, false));
    assert_eq!(kept(&copies, 1), (false, false, false));
    fill(&copies, 1);
    arm(&copies, copies.note(session(1)), 10);
    prove(&copies, vec![row(5)]);
    assert_eq!(swing(&copies), (true, true, true, true));
    assert_eq!(kept(&copies, 1), (true, true, true));
}

/// The copies were read at revision 4. The first proof sees 5 and cannot tell when the outside
/// write ran, so it keeps nothing that was read before it.
#[tokio::test(start_paused = true)]
async fn an_outside_change_before_the_first_sight_drops_every_copy() {
    let row = |external_revision| WatchedSession {
        external_revision,
        ..stored(1)
    };
    let copies = OwnerCopies::default();
    prove(&copies, Vec::new());
    fill(&copies, 1);
    let late = copies.note(session(1));
    prove(&copies, vec![row(5)]);
    assert_eq!(kept(&copies, 1), (false, false, false));
    // A read that began before that proof is refused as well.
    copies.install_pvp(late, pvp(fence(1, 1), 1));
    assert_eq!(kept(&copies, 1), (false, false, false));
    fill(&copies, 1);
    prove(&copies, vec![row(5)]);
    assert_eq!(kept(&copies, 1), (true, true, true));
}

#[tokio::test(start_paused = true)]
async fn an_outside_change_during_a_newer_read_is_judged_by_the_next_proof() {
    let row = |external_revision| WatchedSession {
        external_revision,
        ..stored(1)
    };
    let copies = filled(1);
    prove(&copies, vec![row(0)]);
    let round = copies.begin_round();
    copies.drop_part(Whose::Session(session(1)), Part::Pvp);
    copies.settle(&round, &watch(OwnerStanding::Held, vec![row(2)]));
    assert_eq!(kept(&copies, 1), (true, true, false));
    prove(&copies, vec![row(2)]);
    assert_eq!(kept(&copies, 1), (false, false, false));
}

#[tokio::test(start_paused = true)]
async fn a_relogin_never_sees_the_copies_of_the_old_session() {
    let copies = armed(10);
    let late = copies.note(session(1));
    prove(
        &copies,
        vec![WatchedSession {
            ended: true,
            identity: None,
            ..armed_row(10)
        }],
    );
    let next = session(2);
    let note = copies.note(next);
    assert_eq!(kept(&copies, 2), (false, false, false));
    assert!(copies.swing(next).is_none());
    // A read of the old session that ends now reaches neither session.
    arm(&copies, late, 10);
    assert!(copies.swing(next).is_none());
    assert_eq!(swing(&copies), (false, false, false, false));
    // The old values are refused under the new session's own note, too.
    arm(&copies, note, 10);
    assert!(copies.swing(next).is_none());
}

#[tokio::test(start_paused = true)]
async fn an_install_under_another_connection_replaces_the_old_identity() {
    let copies = filled(1);
    let note = copies.note(session(1));
    copies.install_pvp(note, pvp(fence(1, 2), 1));
    assert_eq!(kept(&copies, 1), (false, false, true));
}

#[tokio::test(start_paused = true)]
async fn a_write_during_a_read_refuses_the_value() {
    let copies = filled(1);
    let note = copies.note(session(1));
    drop(copies.writing(Whose::Session(session(1)), Part::Worn));
    assert!(!copies.unmoved(note));
    copies.install_worn(note, &worn(fence(1, 1).item_fence(), 1));
    assert_eq!(kept(&copies, 1), (false, true, true));
    let again = copies.note(session(1));
    assert!(copies.unmoved(again));
    copies.install_worn(again, &worn(fence(1, 1).item_fence(), 2));
    assert_eq!(kept(&copies, 1), (true, true, true));
}

#[tokio::test(start_paused = true)]
async fn a_note_of_a_forgotten_session_installs_nothing() {
    let copies = filled(1);
    let note = copies.note(session(1));
    copies.forget(session(1));
    copies.install_pvp(note, pvp(fence(1, 1), 1));
    let _ = copies.note(session(1));
    copies.install_pvp(note, pvp(fence(1, 1), 1));
    assert_eq!(kept(&copies, 1), (false, false, false));
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_write_drops_the_copy() {
    let copies = filled(1);
    let write = async {
        let _writing = copies.writing(Whose::Session(session(1)), Part::Pvp);
        std::future::pending::<()>().await;
    };
    assert!(
        tokio::time::timeout(Duration::from_millis(1), write)
            .await
            .is_err()
    );
    assert_eq!(kept(&copies, 1), (true, true, false));
}

#[tokio::test(start_paused = true)]
async fn a_command_answered_from_memory_keeps_the_copies_once() {
    let copies = filled(1);
    copies.keep_after_command(session(1));
    copies.after_command(session(1));
    assert_eq!(kept(&copies, 1), (true, true, true));
    copies.after_command(session(1));
    assert_eq!(kept(&copies, 1), (false, false, false));
    // A write inside the kept command still reaches its own copy.
    fill(&copies, 1);
    copies.keep_after_command(session(1));
    drop(copies.writing(Whose::Session(session(1)), Part::Pvp));
    copies.after_command(session(1));
    assert_eq!(kept(&copies, 1), (true, true, false));
}

#[tokio::test(start_paused = true)]
async fn a_character_or_everyone_reaches_the_right_sessions() {
    let copies = filled(1);
    fill(&copies, 2);
    drop(copies.writing(Whose::Character(id(2)), Part::All));
    assert_eq!(kept(&copies, 1), (true, true, true));
    assert_eq!(kept(&copies, 2), (false, false, false));
    // A session whose first read still runs has no identity yet.
    let reading = copies.note(session(3));
    drop(copies.writing(Whose::Character(id(3)), Part::Worn));
    assert!(!copies.unmoved(reading));
    drop(copies.writing(Whose::Everyone, Part::Worn));
    assert_eq!(kept(&copies, 1), (false, true, true));
}

#[tokio::test(start_paused = true)]
async fn committed_imbuement_times_are_taken_only_from_their_exact_predecessor() {
    let copies = filled(1);
    let writing = || copies.writing(Whose::Session(session(1)), Part::Worn);
    writing().imbuements_debited(&[debit(5_000, 4_000)]);
    let next = copies.worn(session(1)).expect("next value");
    assert_eq!(next.imbuements()[0].remaining_ms, 4_000);
    let mut row = stored(1);
    row.worn = Some(next.watch_stamp());
    prove(&copies, vec![row]);
    assert!(copies.worn(session(1)).is_some());

    writing().imbuements_debited(&[debit(5_000, 3_000)]);
    assert!(copies.worn(session(1)).is_none(), "another predecessor");

    let copies = filled(1);
    copies
        .writing(Whose::Session(session(1)), Part::Worn)
        .imbuements_debited(&[debit(5_000, 0)]);
    assert!(copies.worn(session(1)).is_none(), "an expiry is read again");
}

#[tokio::test(start_paused = true)]
async fn a_round_never_judges_a_copy_that_changed_while_it_ran() {
    let copies = filled(1);
    let round = copies.begin_round();
    drop(copies.writing(Whose::Session(session(1)), Part::Worn));
    let note = copies.note(session(1));
    copies.install_worn(note, &worn(fence(1, 1).item_fence(), 2));
    // The round's snapshot still has revision 1.
    copies.settle(&round, &watch(OwnerStanding::Held, vec![stored(1)]));
    assert_eq!(kept(&copies, 1), (true, true, true));
    let mut row = stored(1);
    row.worn = Some(worn(fence(1, 1).item_fence(), 2).watch_stamp());
    prove(&copies, vec![row]);
    assert_eq!(kept(&copies, 1), (true, true, true));
}

#[tokio::test(start_paused = true)]
async fn the_age_counts_from_the_start_of_the_last_successful_read() {
    let copies = filled(1);
    let round = copies.begin_round();
    tokio::time::advance(HOLD_AFTER - Duration::from_millis(1)).await;
    copies.settle(&round, &watch(OwnerStanding::Held, vec![stored(1)]));
    assert!(!copies.holds());
    tokio::time::advance(Duration::from_millis(1)).await;
    assert!(copies.holds());
    assert_eq!(kept(&copies, 1), (false, false, false), "too old to use");
    // The next success resumes the channel with the copies it still matches.
    prove(&copies, vec![stored(1)]);
    assert!(!copies.holds());
    assert_eq!(kept(&copies, 1), (true, true, true));
}

#[test]
fn a_poisoned_lock_holds_the_channel() {
    let copies = OwnerCopies::default();
    assert!(!copies.holds());
    let poisoned = std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let _guard = copies.0.lock();
                std::panic::resume_unwind(Box::new("poison"));
            })
            .join()
            .is_err()
    });
    assert!(poisoned);
    assert!(copies.holds());
}

#[tokio::test(start_paused = true)]
async fn a_replaced_owner_holds_for_good_and_a_suspended_one_reads_again() {
    let copies = filled(1);
    let round = copies.begin_round();
    assert!(!copies.settle(&round, &watch(OwnerStanding::Suspended, Vec::new())));
    assert_eq!(kept(&copies, 1), (false, false, false));
    assert!(!copies.holds());

    let copies = filled(1);
    let round = copies.begin_round();
    assert!(copies.settle(&round, &watch(OwnerStanding::Replaced, Vec::new())));
    assert_eq!(kept(&copies, 1), (false, false, false));
    assert!(copies.holds());
    prove(&copies, Vec::new());
    assert!(copies.holds());
}

#[tokio::test(start_paused = true)]
async fn an_ended_session_is_closed_only_after_several_reads() {
    let copies = filled(1);
    let mut row = stored(1);
    row.ended = true;
    row.identity = None;
    for _ in 1..ENDED_READS {
        prove(&copies, vec![row.clone()]);
        assert!(!copies.session_ended(session(1)));
    }
    prove(&copies, vec![row]);
    assert!(copies.session_ended(session(1)));
    assert!(copies.begin_round().sessions.is_empty(), "no longer asked");
    fill(&copies, 1);
    assert_eq!(kept(&copies, 1), (false, false, false));
    for _ in ENDED_READS..FORGOTTEN_READS {
        prove(&copies, Vec::new());
    }
    assert!(!copies.session_ended(session(1)));
}

#[tokio::test(start_paused = true)]
async fn the_world_policy_is_read_again_after_a_new_publication() {
    let copies = filled(1);
    assert_eq!(copies.optional_pvp(session(1)), None);
    copies.install_world(
        copies.note_world(),
        crate::durability::spell_field_policy::FieldWorldType::NoPvp,
    );
    assert_eq!(copies.optional_pvp(session(1)), Some(true));
    assert_eq!(copies.optional_pvp(session(2)), None, "no proven session");
    let reading = copies.note_world();
    let round = copies.begin_round();
    let mut published = watch(OwnerStanding::Held, vec![stored(1)]);
    published.publication = Some("2".into());
    copies.settle(&round, &published);
    assert_eq!(copies.optional_pvp(session(1)), None);
    copies.install_world(
        reading,
        crate::durability::spell_field_policy::FieldWorldType::NoPvp,
    );
    assert_eq!(copies.optional_pvp(session(1)), None, "read the old policy");
}

#[tokio::test(start_paused = true)]
async fn a_settled_landing_is_remembered_for_the_session_only() {
    let copies = filled(1);
    assert!(!copies.discovery_settled(session(1)));
    copies.settle_discovery(session(1));
    drop(copies.writing(Whose::Session(session(1)), Part::Discovery));
    assert!(copies.discovery_settled(session(1)));
    copies.forget(session(1));
    assert!(!copies.discovery_settled(session(1)));
}

const ARROWS: [u8; 16] = [7; 16];
const QUIVER_SLOT: u8 = 6;

fn arrow() -> TypedDefinitionRef {
    TypedDefinitionRef {
        family: "Item".into(),
        production_key: "source:arrow".into(),
        revision_ref: "r1".into(),
    }
}

fn arrows(quantity: u32, state_revision: u64) -> EquippedItem {
    EquippedItem {
        tier: 0,
        slot: QUIVER_SLOT,
        item_instance_id: ARROWS,
        definition: arrow(),
        quantity,
        state_revision,
        wear: None,
    }
}

fn shot(quantity_before: u32, state_revision: u64) -> DurableInventoryConsumption {
    DurableInventoryConsumption {
        item_instance_id: ARROWS,
        definition: QualifiedItemDefinition {
            definition: arrow(),
            content_generation_digest: [1; 32],
            materializable: true,
            movable: true,
            stack_maximum: 100,
            container_capacity: None,
            inventory_destination: true,
            ground_destination: true,
            decay: None,
            decay_chain: Vec::new(),
            field_class: SpellFieldClass::NotField,
        },
        state_revision,
        quantity_before,
        quantity_after: quantity_before - 1,
        custody: InventoryCustody::Container {
            parent: [8; 16],
            ordinal: 1,
        },
        caster_ground: GroundPlacement {
            spatial_position: vec![0; 10],
            corpse_ref: Vec::new(),
            map_revision: "map".into(),
            content_revision: "content".into(),
            native_room_placement_context: vec![3; 32],
        },
    }
}

/// A session that holds every copy of a swing, with `quantity` arrows.
fn armed(quantity: u32) -> OwnerCopies {
    let copies = filled(1);
    arm(&copies, copies.note(session(1)), quantity);
    assert_eq!(swing(&copies), (true, true, true, true));
    copies
}

fn arm(copies: &OwnerCopies, note: Note, quantity: u32) {
    copies.install_swing(
        note,
        &worn(fence(1, 1).item_fence(), 1),
        QuiverCopy {
            entries: Arc::new(vec![arrows(quantity, 5)]),
            slots: vec![QUIVER_SLOT],
            places: Arc::new([(ARROWS, ([8; 16], 1))].into()),
        },
        Some(TalismanCopy {
            snapshot: Arc::default(),
            stamp: Some("3:4:9".into()),
        }),
        Some("2:7".into()),
    );
}

/// The stored rows of the copies of [`armed`].
fn armed_row(quantity: u32) -> WatchedSession {
    WatchedSession {
        quiver: vec![arrows(quantity, 5).quiver_stamp()],
        proficiency: Some("2:7".into()),
        talisman: Some("3:4:9".into()),
        ..stored(1)
    }
}

/// The worn, quiver, proficiency and talisman copies held.
fn swing(copies: &OwnerCopies) -> (bool, bool, bool, bool) {
    let worn = copies.worn(session(1)).is_some();
    copies
        .swing(session(1))
        .map_or((worn, false, false, false), |held| {
            (worn, true, held.proficiency, held.talisman.is_some())
        })
}

fn quiver(copies: &OwnerCopies) -> Option<(u32, u64)> {
    copies
        .swing(session(1))
        .map(|held| (held.quiver[0].quantity, held.quiver[0].state_revision))
}

#[tokio::test(start_paused = true)]
async fn each_swing_value_is_dropped_by_its_own_writer() {
    let after = |part| {
        let copies = armed(10);
        drop(copies.writing(Whose::Session(session(1)), part));
        swing(&copies)
    };
    assert_eq!(after(Part::Quiver), (true, false, false, false));
    assert_eq!(after(Part::Proficiency), (true, true, false, true));
    assert_eq!(after(Part::Talisman), (true, true, true, false));
    // The quiver and the talisman are worn: their copies end with the worn copy.
    assert_eq!(after(Part::Worn), (false, false, false, false));
    assert_eq!(after(Part::All), (false, false, false, false));
}

#[tokio::test(start_paused = true)]
async fn each_stored_swing_value_that_moved_drops_only_its_own_copy() {
    let changed = |change: fn(&mut WatchedSession)| {
        let copies = armed(10);
        let mut row = armed_row(10);
        change(&mut row);
        prove(&copies, vec![row]);
        assert!(copies.pvp(session(1)).is_some());
        swing(&copies)
    };
    assert_eq!(changed(|_| ()), (true, true, true, true));
    // An entry of a container that is no quiver is not part of the copy.
    assert_eq!(
        changed(|row| row.quiver.push("10:0:other:1:1".into())),
        (true, true, true, true)
    );
    assert_eq!(
        changed(|row| row.quiver = vec![arrows(9, 6).quiver_stamp()]),
        (true, false, false, false)
    );
    assert_eq!(
        changed(|row| row.quiver.clear()),
        (true, false, false, false)
    );
    assert_eq!(
        changed(|row| row.proficiency = Some("2:8".into())),
        (true, true, false, true)
    );
    assert_eq!(
        changed(|row| row.talisman = Some("4:4:9".into())),
        (true, true, true, false)
    );
    assert_eq!(
        changed(|row| row.worn = Some("other".into())),
        (false, false, false, false)
    );
}

#[tokio::test(start_paused = true)]
async fn a_swing_read_that_a_writer_overtook_is_refused() {
    let copies = filled(1);
    let note = copies.note(session(1));
    assert!(note.proven());
    drop(copies.writing(Whose::Session(session(1)), Part::Talisman));
    arm(&copies, note, 10);
    assert_eq!(swing(&copies), (true, false, false, false));
    arm(&copies, copies.note(session(1)), 10);
    assert_eq!(swing(&copies), (true, true, true, true));

    let unproven = OwnerCopies::default();
    let note = unproven.note(session(1));
    assert!(!note.proven());
    arm(&unproven, note, 10);
    assert_eq!(swing(&unproven), (false, false, false, false));
}

#[tokio::test(start_paused = true)]
async fn a_lit_torch_in_the_equipment_shines_until_it_is_put_out() {
    let holding = |torch: u32, revision: u64| {
        let fence = fence(1, 1).item_fence();
        let mut equipment = worn(fence, revision).equipment().clone();
        equipment.items.push(EquippedItem {
            wear: None,
            slot: 10,
            item_instance_id: ITEM,
            definition: TypedDefinitionRef {
                family: "Item".into(),
                production_key: format!("oteryn:item.tibia.i{torch}"),
                revision_ref: "definition-r1".into(),
            },
            quantity: 1,
            state_revision: 1,
            tier: 0,
        });
        Arc::new(MovementEquipmentSnapshot::for_test(
            fence,
            equipment,
            Vec::new(),
        ))
    };
    let look = OwnerCopies::default();
    look.first_glow(look.note(session(1)), &holding(2_921, 2));
    assert_eq!(
        look.glow(session(1)),
        None,
        "an unproven owner keeps nothing"
    );
    // What a join sends shines at once, proven or not, and never overrules the kept gear.
    look.join_glow(session(1), [1_987, 2_921].into_iter());
    assert_eq!(look.glow(session(1)), Some((7, 206)));
    look.join_glow(session(1), [2_920].into_iter());
    assert_eq!(
        look.glow(session(1)),
        None,
        "a resume replaces an old light"
    );
    let geared = filled(1);
    geared.join_glow(session(1), [2_921].into_iter());
    assert_eq!(geared.glow(session(1)), None);

    let copies = filled(1);
    assert_eq!(copies.glow(session(1)), None);
    copies.first_glow(copies.note(session(1)), &holding(2_921, 2));
    assert_eq!(
        copies.glow(session(1)),
        None,
        "a look never overrules the kept gear"
    );
    copies.drop_part(Whose::Session(session(1)), Part::Commanded);
    let note = copies.note(session(1));
    copies.first_glow(note, &holding(2_921, 2));
    assert_eq!(copies.glow(session(1)), Some((7, 206)));
    copies.install_worn(copies.note(session(1)), &holding(2_921, 2));
    assert_eq!(copies.glow(session(1)), Some((7, 206)));
    copies.drop_part(Whose::Session(session(1)), Part::Commanded);
    assert!(copies.worn(session(1)).is_none());
    assert_eq!(
        copies.glow(session(1)),
        Some((7, 206)),
        "the light stays while the gear is read again"
    );
    copies.install_worn(copies.note(session(1)), &holding(2_920, 3));
    assert_eq!(copies.glow(session(1)), None);
}

#[tokio::test(start_paused = true)]
async fn another_worn_read_ends_the_quiver_and_talisman_copies() {
    let copies = armed(10);
    let note = copies.note(session(1));
    copies.install_worn(note, &worn(fence(1, 1).item_fence(), 1));
    assert_eq!(swing(&copies), (true, true, true, true), "the same items");
    copies.install_worn(note, &worn(fence(1, 1).item_fence(), 2));
    assert_eq!(swing(&copies), (true, false, false, false));
}

#[tokio::test(start_paused = true)]
async fn spent_ammunition_is_taken_only_from_its_exact_predecessor() {
    let spend = |copies: &OwnerCopies, spent: &DurableInventoryConsumption| {
        copies
            .writing(Whose::Session(session(1)), Part::Worn)
            .ammunition_spent(spent);
    };
    let copies = armed(10);
    let reading = copies.note(session(1));
    spend(&copies, &shot(10, 5));
    assert_eq!(quiver(&copies), Some((9, 6)));
    assert!(!copies.unmoved(reading), "a read during the shot is old");
    let mut row = armed_row(10);
    row.quiver = vec![arrows(9, 6).quiver_stamp()];
    prove(&copies, vec![row]);
    assert_eq!(quiver(&copies), Some((9, 6)));
    spend(&copies, &shot(9, 6));
    assert_eq!(quiver(&copies), Some((8, 7)));

    for wrong in [shot(9, 5), shot(10, 6), {
        DurableInventoryConsumption {
            item_instance_id: [9; 16],
            ..shot(10, 5)
        }
    }] {
        let copies = armed(10);
        spend(&copies, &wrong);
        assert_eq!(swing(&copies), (false, false, false, false));
    }
    let copies = armed(1);
    spend(&copies, &shot(1, 5));
    assert_eq!(swing(&copies), (false, false, false, false), "the last one");
    // A thrown weapon leaves its equipment slot, not a quiver.
    let copies = armed(10);
    spend(
        &copies,
        &DurableInventoryConsumption {
            custody: InventoryCustody::Equipment {
                slot: QUIVER_SLOT,
                equipment_revision: 1,
            },
            ..shot(10, 5)
        },
    );
    assert_eq!(swing(&copies), (false, false, false, false));
}

fn timer_facts(tag: u8, guild: Option<(u8, &[u8])>) -> TimerFacts {
    TimerFacts {
        session: session(tag),
        character: id(tag),
        connection_generation: 1,
        guild: guild.map(|(guild, enemies)| GuildStanding {
            guild: id(guild),
            enemies: enemies.iter().map(|enemy| id(*enemy)).collect(),
        }),
    }
}

fn ordinary(tag: u8) -> OrdinarySession {
    OrdinarySession {
        session: session(tag),
        character: id(tag),
        connection_generation: 1,
        unmuted: true,
    }
}

/// Installs a read that began now. Another test of this process may announce a change at any
/// time, so the answer is asked again until no change fell between the read and the question.
fn installed_ordinary(copies: &OwnerCopies, read: &[OrdinarySession], asking: u8) -> bool {
    loop {
        let changes = enforcement_changes();
        copies.install_ordinary(Instant::now(), changes, read.to_vec());
        let answer = copies.ordinary(&fence(asking, 1).item_fence());
        if changes == enforcement_changes() {
            return answer;
        }
    }
}

#[tokio::test(start_paused = true)]
async fn an_ordinary_session_is_known_for_one_round_and_for_its_own_connection() {
    let copies = OwnerCopies::default();
    assert!(
        !installed_ordinary(&copies, &[ordinary(1)], 1),
        "not proven"
    );
    assert!(!prove(&copies, Vec::new()));
    assert!(installed_ordinary(&copies, &[ordinary(1)], 1));
    assert!(!installed_ordinary(&copies, &[ordinary(1)], 2), "not read");
    assert!(
        !installed_ordinary(&copies, &[ordinary(2)], 1),
        "left out since the read found something"
    );
    let reconnected = OrdinarySession {
        connection_generation: 2,
        ..ordinary(1)
    };
    assert!(!installed_ordinary(&copies, &[reconnected], 1));
    assert!(installed_ordinary(&copies, &[ordinary(1)], 1));
    tokio::time::advance(Duration::from_millis(250)).await;
    assert!(
        !copies.ordinary(&fence(1, 1).item_fence()),
        "one round has passed"
    );
}

#[tokio::test(start_paused = true)]
async fn only_a_read_without_a_mute_answers_for_the_mute_check() {
    let copies = OwnerCopies::default();
    assert!(!prove(&copies, Vec::new()));
    let muted = OrdinarySession {
        unmuted: false,
        ..ordinary(2)
    };
    loop {
        let changes = enforcement_changes();
        copies.install_ordinary(Instant::now(), changes, vec![ordinary(1), muted]);
        let answers = [1, 2, 3].map(|tag| copies.unmuted(session(tag)));
        if changes == enforcement_changes() {
            assert_eq!(answers, [true, false, false]);
            break;
        }
    }
    drop(EnforcementChange::begin());
    assert!(!copies.unmuted(session(1)), "a stored mute is not missed");
    loop {
        let changes = enforcement_changes();
        copies.install_ordinary(Instant::now(), changes, vec![ordinary(1)]);
        tokio::time::advance(Duration::from_millis(900)).await;
        let fence = fence(1, 1).item_fence();
        let bridged = copies.unmuted(session(1)) && copies.ordinary_lately(&fence);
        let on_time = copies.ordinary(&fence);
        if changes == enforcement_changes() {
            assert!(bridged, "a late read of the Channel is bridged");
            assert!(!on_time, "a late read allows no command short cut");
            break;
        }
    }
    tokio::time::advance(Duration::from_millis(100)).await;
    assert!(!copies.unmuted(session(1)), "one second has passed");
    assert!(!copies.ordinary_lately(&fence(1, 1).item_fence()));
}

#[tokio::test(start_paused = true)]
async fn an_announced_enforcement_change_ends_the_short_cut_of_every_channel() {
    let channels = [OwnerCopies::default(), OwnerCopies::default()];
    for copies in &channels {
        assert!(!prove(copies, Vec::new()));
        assert!(installed_ordinary(copies, &[ordinary(1)], 1));
    }
    // A read that began before the COMMIT may have missed the change, however late it ends.
    let before = enforcement_changes();
    drop(EnforcementChange::begin());
    for copies in &channels {
        assert!(!copies.ordinary(&fence(1, 1).item_fence()));
        copies.install_ordinary(Instant::now(), before, vec![ordinary(1)]);
        assert!(!copies.ordinary(&fence(1, 1).item_fence()));
        assert!(installed_ordinary(copies, &[ordinary(1)], 1));
    }
}

#[tokio::test(start_paused = true)]
async fn guild_emblems_follow_the_wars_of_both_guilds() {
    let copies = OwnerCopies::default();
    assert!(!prove(&copies, Vec::new()));
    let read = vec![
        timer_facts(1, Some((0x21, &[0x22]))),
        timer_facts(2, Some((0x21, &[0x22]))),
        timer_facts(3, Some((0x22, &[0x21]))),
        timer_facts(4, Some((0x23, &[0x24]))),
        timer_facts(5, Some((0x25, &[]))),
        timer_facts(6, None),
    ];
    copies.install_facts(Instant::now(), read);
    let viewed: Vec<[u8; 16]> = (1..=6).map(id).collect();
    let seen = |observer: u8| {
        copies
            .guild_emblems(&fence(observer, 1).item_fence(), &viewed)
            .map(|emblems| {
                emblems
                    .into_iter()
                    .map(|(_, emblem)| emblem)
                    .collect::<Vec<_>>()
            })
    };
    let expected = |emblems: [Emblem; 5]| Some(emblems.to_vec());
    assert_eq!(
        seen(1),
        expected([
            Emblem::Ally,
            Emblem::Ally,
            Emblem::Enemy,
            Emblem::Neutral,
            Emblem::Other
        ])
    );
    assert_eq!(
        seen(6),
        expected([
            Emblem::Neutral,
            Emblem::Neutral,
            Emblem::Neutral,
            Emblem::Neutral,
            Emblem::Other
        ]),
        "an observer without a guild"
    );
    assert_eq!(seen(7), None, "the observer is not known");
    assert_eq!(
        copies.guild_emblems(&fence(1, 1).item_fence(), &[id(1), id(9)]),
        None,
        "a viewed Character is not known"
    );
}

/// The equipment a swing weapon was taken from outlives a dropped copy, but not a change.
#[tokio::test(start_paused = true)]
async fn the_swing_equipment_moves_with_a_change_and_not_with_a_drop() {
    let tag = session(1);
    let read = |copies: &OwnerCopies| {
        let mark = copies.gear_of(copies.note(tag)).expect("mark");
        assert_eq!(copies.gear_state(tag, mark), GearState::Watched);
        mark
    };
    // Commands, hits and another writer that names no row leave it to the stamps.
    let copies = armed(10);
    let mark = read(&copies);
    for (revision, part) in [(1, Part::Commanded), (2, Part::All), (3, Part::Pvp)] {
        copies.drop_part(Whose::Session(tag), part);
        tokio::time::advance(READ_EVERY).await;
        prove(
            &copies,
            vec![WatchedSession {
                external_revision: revision,
                ..armed_row(10)
            }],
        );
        assert_eq!(copies.gear_state(tag, mark), GearState::Watched);
        assert_eq!(swing(&copies), (false, false, false, false));
    }
    // The proof finds what no writer named, although a command dropped the copies since the
    // round began.
    for row in [
        armed_row(9),
        WatchedSession {
            worn: Some("other".into()),
            ..armed_row(10)
        },
    ] {
        let copies = armed(10);
        let mark = read(&copies);
        tokio::time::advance(READ_EVERY).await;
        let round = copies.begin_round();
        copies.drop_part(Whose::Session(tag), Part::Commanded);
        copies.settle(&round, &watch(OwnerStanding::Held, vec![row]));
        assert_eq!(copies.gear_state(tag, mark), GearState::Moved);
    }
    // A named change needs no proof, and another reading of the equipment is one too.
    for part in [Part::Worn, Part::Quiver] {
        let copies = armed(10);
        let mark = read(&copies);
        drop(copies.writing(Whose::Session(tag), part));
        assert_eq!(copies.gear_state(tag, mark), GearState::Moved);
    }
    let copies = armed(10);
    let mark = read(&copies);
    arm(&copies, copies.note(tag), 10);
    assert_eq!(copies.gear_state(tag, mark), GearState::Watched);
    arm(&copies, copies.note(tag), 9);
    assert_eq!(copies.gear_state(tag, mark), GearState::Moved);
    copies.forget(tag);
    assert_eq!(copies.gear_state(tag, mark), GearState::Moved);
}

/// A banker's words read the robbery from the one proof read of the Channel.
#[tokio::test(start_paused = true)]
async fn a_banker_knows_the_robbery_only_from_a_current_proof() {
    let copies = OwnerCopies::default();
    assert_eq!(copies.robbery_in("thais"), None);
    let round = copies.begin_round();
    let robbed = |standing, city: Option<&str>| OwnerWatch {
        robbed_city: city.map(str::to_owned),
        ..watch(standing, Vec::new())
    };
    copies.settle(&round, &robbed(OwnerStanding::Held, Some("thais")));
    assert_eq!(copies.robbery_in("thais"), Some(true));
    assert_eq!(copies.robbery_in("carlin"), Some(false));
    copies.settle(&round, &robbed(OwnerStanding::Held, None));
    assert_eq!(copies.robbery_in("thais"), Some(false));
    tokio::time::advance(HOLD_AFTER).await;
    assert_eq!(copies.robbery_in("thais"), None, "the proof is too old");
    let round = copies.begin_round();
    copies.settle(&round, &robbed(OwnerStanding::Held, None));
    copies.settle(&round, &robbed(OwnerStanding::Suspended, Some("thais")));
    assert_eq!(copies.robbery_in("thais"), None, "the scope is not held");
}

/// Without a proof nothing watches the equipment, but a writer of this channel still ends it.
#[tokio::test(start_paused = true)]
async fn an_unproven_channel_still_knows_its_own_equipment_changes() {
    let copies = OwnerCopies::default();
    let tag = session(1);
    let mark = copies.gear(tag).expect("mark");
    assert_eq!(copies.gear_state(tag, mark), GearState::Unwatched);
    copies.drop_part(Whose::Session(tag), Part::Commanded);
    assert_eq!(copies.gear_state(tag, mark), GearState::Unwatched);
    copies.drop_part(Whose::Character(id(1)), Part::Worn);
    assert_eq!(copies.gear_state(tag, mark), GearState::Moved);
}

/// Keeps what a stored cast of `tag` read, as the cast itself does after its COMMIT.
fn keep_cast(copies: &OwnerCopies, tag: u8, unskulled: Option<bool>) {
    keep_cast_of(copies, copies.note(session(tag)), tag, unskulled);
}

/// As [`keep_cast`], for a read that began at `note`.
fn keep_cast_of(copies: &OwnerCopies, note: Note, tag: u8, unskulled: Option<bool>) {
    let fence = fence(tag, 1).item_fence();
    let read = OwnedCastRead::for_test(RawCastDurableFacts {
        learned: std::collections::BTreeSet::new(),
        account: id(0x21),
        loyalty_points: 0,
        equipment: worn(fence, 1).equipment().clone(),
        build: DurableBuildState::new("druid", (0, 0), [(10, 0); 7]).expect("build"),
        level: 25,
        command: CommandRef::new(session(tag), CommandId::new(1).expect("command")),
        fence,
    });
    copies.install_cast(
        note,
        read,
        (false, BountyTalismanSnapshot::default()),
        unskulled,
    );
}

fn casts(copies: &OwnerCopies, tag: u8) -> Option<bool> {
    copies.caster(session(tag)).map(|caster| caster.unskulled)
}

#[tokio::test(start_paused = true)]
async fn a_caster_is_kept_until_something_that_a_cast_reads_is_written() {
    let writes = |part| {
        let copies = filled(1);
        keep_cast(&copies, 1, Some(true));
        assert_eq!(casts(&copies, 1), Some(true));
        drop(copies.writing(Whose::Session(session(1)), part));
        casts(&copies, 1)
    };
    for part in [
        Part::All,
        Part::Commanded,
        Part::Worn,
        Part::Quiver,
        Part::Talisman,
        Part::Access,
    ] {
        assert_eq!(writes(part), None, "{part:?}");
    }
    for part in [Part::Proficiency, Part::Discovery] {
        assert_eq!(writes(part), Some(true), "{part:?}");
    }
    // A death by a player can give a skull: the caster stays, the answer is asked again.
    assert_eq!(writes(Part::Pvp), Some(false));
}

#[tokio::test(start_paused = true)]
async fn a_cast_that_asked_for_no_skull_changes_no_answer() {
    let copies = filled(1);
    keep_cast(&copies, 1, None);
    assert_eq!(casts(&copies, 1), Some(false));
    keep_cast(&copies, 1, Some(true));
    keep_cast(&copies, 1, None);
    assert_eq!(casts(&copies, 1), Some(true));
    keep_cast(&copies, 1, Some(false));
    assert_eq!(casts(&copies, 1), Some(false));
}

#[tokio::test(start_paused = true)]
async fn a_stored_promotion_and_a_long_time_end_a_kept_caster() {
    let copies = filled(1);
    keep_cast(&copies, 1, Some(true));
    prove(&copies, vec![stored(1)]);
    assert_eq!(casts(&copies, 1), Some(true));
    let mut promoted = stored(1);
    promoted.promoted = true;
    prove(&copies, vec![promoted]);
    assert_eq!(casts(&copies, 1), None);

    let copies = filled(1);
    keep_cast(&copies, 1, Some(true));
    for _ in 0..CAST_FOR.as_secs() {
        assert_eq!(casts(&copies, 1), Some(true));
        tokio::time::advance(Duration::from_secs(1)).await;
        prove(&copies, vec![stored(1)]);
    }
    assert_eq!(casts(&copies, 1), None);
}

#[tokio::test(start_paused = true)]
async fn a_cast_from_memory_keeps_its_caster_over_the_end_of_its_command() {
    let copies = filled(1);
    keep_cast(&copies, 1, Some(true));
    copies.keep_after_command(session(1));
    copies.after_command(session(1));
    assert_eq!(casts(&copies, 1), Some(true));
    copies.after_command(session(1));
    assert_eq!(
        casts(&copies, 1),
        None,
        "another command may write anything"
    );
}
