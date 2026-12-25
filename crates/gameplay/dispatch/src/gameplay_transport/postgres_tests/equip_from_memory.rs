//! Helmets that are put on, changed and taken off before anything is saved. The player wears what
//! memory says at once, and the save leaves each helmet in exactly one place.
use super::full_world_support::*;
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::memory_cast_fixtures::{Owner, prove};
use crate::ability::creature_bite::CreatureBiteVitals;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::{observe_passes, with_single_stalled_commit_response};
use crate::gameplay_transport::channel_journal::{RunEnd, Unsaved};
use crate::gameplay_transport::item_move::{EquipmentMove, LoopMoveResult};
use crate::gameplay_transport::owner_copy::Part;
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::item_view::EquipmentSlot;

const STEEL: (u8, &str, i64) = (90, "oteryn:item.tibia.i3351", 20);
const BRASS: (u8, &str, i64) = (92, "oteryn:item.tibia.i3354", 30);
const HEAD: i16 = 1;

#[derive(Clone, Copy)]
enum Case {
    Changes,
    Death,
}

#[test]
fn helmets_are_changed_from_memory_and_saved_once_postgres() -> TestResult {
    run_case("equip-from-memory", Case::Changes)
}

#[test]
fn a_death_waits_for_the_save_of_the_gear_postgres() -> TestResult {
    run_case("equip-before-death", Case::Death)
}

fn run_case(name: &str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_with_stack(name, scenario_thread::LARGE_STACK_BYTES, move || {
        scenario(case)
    })
}

fn scenario(case: Case) -> TestResult {
    world_scenario!(
        "equip_from_memory",
        |h,
         _request,
         seal,
         authority,
         world_id,
         native,
         world,
         cells,
         room,
         pin,
         deps,
         actor,
         session,
         owner,
         fence,
         admitted| {
            seed_helmets(&h).await?;
            let player = (actor, session);
            let outcome = match case {
                Case::Changes => change_helmets(&h, &owner, player, fence).await,
                Case::Death => die_in_a_new_helmet(&h, &owner, player, fence).await,
            };
            drop(owner);
            drop(authority);
            drop(seal);
            // A failed check still removes its database.
            let cleanup = h.cleanup().await;
            outcome?;
            cleanup
        }
    )
}

/// Test-only custody: both helmets in the main backpack.
async fn seed_helmets(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (seed, key, ordinal) in [STEEL, BRASS] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            crate::durability::item_fee_burn::test_support::item(seed, key, "definition-r1", 1),
        ))
        .execute(&mut *tx)
        .await?;
        let placed = sqlx::query(
            "INSERT INTO game_item_container_entries(character_id,world_id,parent_item_instance_id,\
             item_instance_id,placement_ordinal,placed_transaction_id) \
             SELECT character_id,world_id,item_instance_id,encode($2,'hex')::uuid,$3::bigint,\
             encode($2,'hex')::uuid FROM game_item_container_slots \
             WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .bind(id(seed).as_slice())
        .bind(ordinal)
        .execute(&mut *tx)
        .await?;
        assert_eq!(placed.rows_affected(), 1);
    }
    tx.commit().await?;
    Ok(())
}

/// Where a stored item is, and its state revision. The place is a slot or a backpack ordinal.
#[derive(Debug, PartialEq, sqlx::FromRow)]
struct Stored {
    slot: Option<i16>,
    ordinal: Option<i64>,
    state_revision: i64,
}

async fn stored(h: &Harness, seed: u8) -> TestResult<Stored> {
    Ok(sqlx::query_as(
        "SELECT s.slot, e.placement_ordinal::bigint AS ordinal, \
                i.state_revision::bigint AS state_revision \
           FROM game_item_instances i \
           LEFT JOIN game_character_equipment_slots s USING (item_instance_id) \
           LEFT JOIN game_item_container_entries e USING (item_instance_id) \
          WHERE i.item_instance_id=encode($1,'hex')::uuid AND i.lifecycle=1",
    )
    .bind(id(seed).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

/// The stored moves of gear and the stored revision of the gear.
async fn saved(h: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_equipment_receipts), revision::bigint \
           FROM game_character_equipment_state WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

/// What the player has on the head, with its state revision.
async fn on_head(
    owner: &Owner<'_, '_, '_>,
    (actor, session): (ExactActorRef, GameSessionId),
) -> TestResult<Option<([u8; 16], u64)>> {
    let worn = owner
        .worn_equipment(actor, session)
        .await
        .ok_or("worn equipment")?;
    Ok(worn
        .items
        .iter()
        .find(|item| item.slot == 1)
        .map(|item| (item.item_instance_id, item.state_revision)))
}

/// The list is on, and what `session` wears may be kept.
async fn remember(owner: &Owner<'_, '_, '_>, session: GameSessionId) -> TestResult {
    owner.open_list(true).await.ok_or("a new list")?;
    prove(owner).await?;
    // The first sight of the session comes before its copies are read, or it drops them.
    let _ = owner.states.owner_copies.note(session);
    prove(owner).await
}

/// The store draws what a death costs out of the gear that it knows, so the death waits for the
/// save of the helmet.
async fn die_in_a_new_helmet(
    h: &Harness,
    owner: &Owner<'_, '_, '_>,
    (actor, session): (ExactActorRef, GameSessionId),
    fence: CurrentCharacterItemFence,
) -> TestResult {
    remember(owner, session).await?;
    let command = UseCommand {
        game_session_id: session,
        command_id: 1,
        item_fence: Some(fence),
    };
    let request = EquipmentMove::Equip {
        item: ItemKey::Instance(id(STEEL.0)),
        to: EquipmentSlot::Head,
    };
    assert_eq!(
        owner
            .equip_carried_from_memory(actor, command, request)
            .await,
        Some(LoopMoveResult::Committed)
    );
    let death = {
        let mut runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let now = crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
            owner.owner_now().get(),
        );
        states
            .apply_creature_damage(&mut runtime, actor, session, 100_000, now)
            .ok_or("damage")?;
        states
            .player_death(&runtime, actor, session)
            .ok_or("death")?
    };
    // Nobody saves now: the death is not settled, and the next turn tries it again.
    assert!(
        !owner
            .flush_training_before_death(actor, session, death, false)
            .await
    );
    assert_eq!(saved(h).await?, (0, 1));
    let stop = CancellationToken::new();
    let (end, ()) = tokio::join!(owner.run_list_saver(&stop), async {
        owner
            .flush_training_before_death(actor, session, death, false)
            .await;
        stop.cancel();
    });
    assert_eq!(end, RunEnd::Saved);
    assert_eq!(saved(h).await?, (1, 2));
    assert_eq!(stored(h, STEEL.0).await?.slot, Some(HEAD));
    Ok(())
}

async fn change_helmets(
    h: &Harness,
    owner: &Owner<'_, '_, '_>,
    player: (ExactActorRef, GameSessionId),
    fence: CurrentCharacterItemFence,
) -> TestResult {
    let (actor, session) = player;
    let equip = |number, request| {
        let command = UseCommand {
            game_session_id: session,
            command_id: number,
            item_fence: Some(fence),
        };
        observe_passes(owner.equip_carried_from_memory(actor, command, request))
    };
    let put_on = |(seed, ..): (u8, &str, i64)| EquipmentMove::Equip {
        item: ItemKey::Instance(id(seed)),
        to: EquipmentSlot::Head,
    };
    let take_off = |(seed, ..): (u8, &str, i64)| EquipmentMove::Unequip {
        item: ItemKey::Instance(id(seed)),
        from: EquipmentSlot::Head,
    };
    let done = Some(LoopMoveResult::Committed);
    let (steel, brass) = (id(STEEL.0), id(BRASS.0));
    let first = [stored(h, STEEL.0).await?, stored(h, BRASS.0).await?];
    assert_eq!(first[0].ordinal, Some(STEEL.2));
    assert_eq!(first[0].slot, None);

    // Without a list every change of gear belongs to its transaction.
    assert_eq!(equip(1, put_on(STEEL)).await.0, None);
    remember(owner, session).await?;

    // The first change reads what is worn and what the two helmets are. Later ones read nothing.
    assert_eq!(equip(2, put_on(STEEL)).await.0, done);
    assert_eq!(
        on_head(owner, player).await?.map(|head| head.0),
        Some(steel)
    );
    let (changed, passes) = equip(3, put_on(BRASS)).await;
    assert_eq!(changed, done);
    assert!(passes <= 1, "only the helmet that memory never saw worn");
    assert_eq!(
        on_head(owner, player).await?.map(|head| head.0),
        Some(brass)
    );
    assert_eq!(equip(4, put_on(STEEL)).await, (done, 0), "it is known now");
    assert_eq!(equip(5, take_off(STEEL)).await, (done, 0));
    assert_eq!(on_head(owner, player).await?, None);
    // The answer was lost and the command comes again.
    assert_eq!(equip(5, take_off(STEEL)).await, (done, 0));
    // What is not worn cannot be taken off: the owner says so in its own words.
    assert_eq!(equip(6, take_off(STEEL)).await.0, None);
    assert_eq!(equip(7, put_on(STEEL)).await, (done, 0));
    let worn = on_head(owner, player).await?.ok_or("a helmet")?;
    assert_eq!(worn.0, steel);

    // Nothing is stored. A process that ends now gives the helmets back as they were, and a
    // writer of the server waits for the save.
    assert_eq!(saved(h).await?, (0, 1));
    assert_eq!(
        [stored(h, STEEL.0).await?, stored(h, BRASS.0).await?],
        first
    );
    assert!(
        owner
            .states
            .server_item_write(session, Part::Worn, Unsaved::RefuseAny)
            .is_none()
    );
    // A proof finds the old rows and takes nothing off.
    prove(owner).await?;
    let (head, passes) = observe_passes(on_head(owner, player)).await;
    assert_eq!((head?, passes), (Some(worn), 0));

    // The session ends. The answer to the first COMMIT is lost, and the repeat finds it.
    let stop = CancellationToken::new();
    let ((end, released), lost) = with_single_stalled_commit_response(0, async {
        tokio::join!(owner.run_list_saver(&stop), async {
            let left = owner.leave_list([fence], Duration::from_secs(60)).await;
            let released = left.is_some();
            drop(left);
            stop.cancel();
            released
        })
    })
    .await;
    assert_eq!(end, RunEnd::Saved);
    assert!(lost, "a save reached COMMIT");
    assert!(released, "every change is saved");
    assert_eq!(saved(h).await?, (5, 6), "each change once");
    assert_eq!(
        stored(h, STEEL.0).await?,
        Stored {
            slot: Some(HEAD),
            ordinal: None,
            state_revision: i64::try_from(worn.1)?,
        },
        "worn, and in no backpack"
    );
    let spare = stored(h, BRASS.0).await?;
    assert_eq!(spare.slot, None);
    assert!(
        spare.ordinal > Some(BRASS.2),
        "it came back behind the rest"
    );
    Ok(())
}
