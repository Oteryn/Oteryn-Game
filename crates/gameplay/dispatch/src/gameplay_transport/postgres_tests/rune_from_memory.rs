//! A rune out of a carried bag is cast from the memory of the Channel: no holder pass, and its
//! charge is saved once, with the list.
use super::death_ml_loss_composed_fixtures::current_fence;
use super::full_world_support::*;
use super::house_transfer_fixtures::hold_holder;
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::memory_cast_fixtures::{Owner, prove, read_ground, receipts, store_druid};
use crate::durability::channel_batch::SaveSession;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::{DurabilityError, HolderBusy, observe_passes};
use crate::gameplay_transport::channel_journal::RunEnd;
use crate::gameplay_transport::connection::{UseCommand, UseOutcome};
use crate::gameplay_transport::rune_use_bridge::{CarriedRuneSource, read_while_busy};
use crate::gameplay_transport::{SQL_RETRY_UNTIL, detect_parked_command};
use crate::spell::Vocation;
use crate::spell::cast::CharacterCastFacts;
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, UseTarget};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::num::{NonZeroU32, NonZeroU64};

const RUNE: &str = "oteryn:item.tibia.i3160";
/// Stored item identities are UUIDv7.
const RUNES: [u8; 16] = [
    0xA5, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 0xA5,
];

#[test]
fn a_rune_out_of_a_bag_makes_no_pass_postgres() -> TestResult {
    run_case("rune-from-memory", true)
}

#[test]
fn without_the_list_every_rune_is_stored_postgres() -> TestResult {
    run_case("rune-without-the-list", false)
}

fn run_case(name: &str, list: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_with_stack(name, scenario_thread::LARGE_STACK_BYTES, move || {
        scenario(list)
    })
}

fn scenario(list: bool) -> TestResult {
    world_scenario!(
        "rune_from_memory",
        actor_capacity: 4,
        cast_facts: CharacterCastFacts {
            vocation: Vocation::Druid,
            level: 25,
            magic_level: 4,
            ..crate::gameplay_transport::actor_spell::tests::FACTS
        },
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
            let _ = (world_id, &world, &room, &pin, &admitted);
            store_druid(&h, 4).await?;
            store_runes(&h).await?;
            {
                let stored = h
                    .root
                    .read_character_build_state(owner.character, fence.character_id)
                    .await
                    .map_err(debug)?;
                let formula = native.training_formula().ok_or("formula")?;
                let runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                // The druid was stored after the admission. A real admission reads the stored
                // build, so the live one starts from it as well.
                states
                    .get_mut(&runtime, actor, session)
                    .ok_or("caster")?
                    .rebase_after_death(&stored);
                assert!(states.load_owned_build(&runtime, actor, session, &stored));
                let state = states
                    .get_mut(&runtime, actor, session)
                    .ok_or("caster")?;
                state
                    .enable_owned_training(&stored, formula)
                    .map_err(debug)?;
                state.set_health_for_test(1);
            }
            h.root
                .initialize_familiar_group(
                    &authority,
                    &h.node,
                    current_fence(&owner, session).await?,
                )
                .await
                .map_err(debug)?;
            owner.open_list(list).await.ok_or("a new list")?;
            owner
                .states
                .spell_states
                .lock()
                .await
                .native_profile_pass
                .set_memory_turn(true);
            let hotkey = native
                .item_index()
                .and_then(|index| index.definition_ref("Item", RUNE, "definition-r1"))
                .ok_or("rune reference")?;
            let outcome = exercise(&h, &mut owner, (actor, session, fence), hotkey, list).await;
            drop(owner);
            drop(authority);
            drop(seal);
            // A failed check still removes its database.
            h.cleanup().await?;
            outcome
        }
    )
}

/// Three runes behind the gold in the main backpack.
async fn store_runes(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let placed = sqlx::query(
        "WITH rune AS (INSERT INTO game_item_instances(item_instance_id,world_id,\
         definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,\
         minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,\
         'definition-r1',3,1,game_character_uuid_v7()) RETURNING item_instance_id) \
         INSERT INTO game_item_container_entries(character_id,world_id,parent_item_instance_id,\
         item_instance_id,placement_ordinal,placed_transaction_id) \
         SELECT bag.character_id,bag.world_id,bag.item_instance_id,rune.item_instance_id,50,\
         game_character_uuid_v7() FROM rune, game_item_container_slots bag \
         WHERE bag.character_id=encode($4,'hex')::uuid",
    )
    .bind(RUNES.as_slice())
    .bind(id(42).as_slice())
    .bind(RUNE)
    .bind(id(41).as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(placed.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

/// The stored quantity of the runes, and how many charges are saved.
async fn stored(h: &Harness) -> TestResult<(i64, i64)> {
    let quantity = sqlx::query_scalar(
        "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(RUNES.as_slice())
    .fetch_one(&h.pool)
    .await?;
    let charges =
        sqlx::query_scalar("SELECT count(*) FROM game_item_use_records WHERE cause_kind=5265")
            .fetch_one(&h.pool)
            .await?;
    Ok((quantity, charges))
}

async fn health(
    owner: &Owner<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
) -> TestResult<u32> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    Ok(states
        .get(&runtime, actor, session)
        .ok_or("caster")?
        .vitals()
        .health)
}

/// The stored rune reads the session, then what is carried. A busy holder on one of these reads
/// is waited for, and is never the answer that the rune was refused.
async fn behind_a_busy_holder(
    h: &Harness,
    owner: &Owner<'_, '_, '_>,
    (actor, session, fence): (ExactActorRef, GameSessionId, CurrentCharacterItemFence),
    caster: EntityRef,
) -> TestResult {
    let rune = async || -> TestResult<Option<UseOutcome>> {
        let intent = UseIntent {
            target: UseTarget::Item(NonZeroU64::new(1).ok_or("handle")?),
            use_with: Some(caster),
            use_with_map_item: None,
            use_with_position: None,
        };
        let command = UseCommand {
            game_session_id: session,
            command_id: 3,
            item_fence: Some(fence),
        };
        Ok(owner
            .use_rune(
                actor,
                command,
                intent,
                Some(ItemKey::Instance(RUNES)),
                true,
                false,
            )
            .await)
    };
    let casts = receipts(h).await?;
    let held = hold_holder(&h.root, Duration::from_millis(500))?;
    // A command without time left is parked, so that its session repeats it.
    let parked = SQL_RETRY_UNTIL
        .scope(
            tokio::time::Instant::now() + Duration::from_millis(50),
            detect_parked_command(rune()),
        )
        .await;
    assert!(parked.is_err(), "the busy holder became an answer");
    assert_eq!((stored(h).await?.0, receipts(h).await?), (3, casts));
    // The same command with its time waits for the holder and is cast.
    let used = rune().await?.ok_or("the rune has no answer")?;
    held.await??;
    assert_eq!(used.disposition, UseDisposition::Committed);
    assert_eq!((stored(h).await?.0, receipts(h).await?), (2, casts + 1));

    // Each read keeps its own turn, and only a busy holder is repeated.
    let mut attempts = 0;
    let read = read_while_busy(&h.root, Some, async || {
        attempts += 1;
        if attempts == 1 {
            Err(DurabilityError::HolderBusy(HolderBusy::for_test()))
        } else {
            Ok(attempts)
        }
    })
    .await;
    assert_eq!(read, Some(2));
    let mut attempts = 0;
    let failed = detect_parked_command(read_while_busy(&h.root, Some, async || {
        attempts += 1;
        Err::<(), _>(DurabilityError::InvalidStoredState)
    }))
    .await;
    assert!(
        matches!(failed, Ok(None)),
        "a real failure is no busy holder"
    );
    assert_eq!(attempts, 1);
    Ok(())
}

async fn exercise(
    h: &Harness,
    owner: &mut Owner<'_, '_, '_>,
    (actor, session, fence): (ExactActorRef, GameSessionId, CurrentCharacterItemFence),
    hotkey: NonZeroU32,
    list: bool,
) -> TestResult {
    let caster = {
        let runtime = owner.runtime.lock().await;
        let entities = runtime.visible_entities();
        let player = entities
            .players
            .iter()
            .find(|player| player.actor == actor)
            .ok_or("positioned caster")?;
        EntityRef {
            identity: actor.placement_identity(),
            generation: player.generation,
        }
    };
    let rune =
        async |owner: &Owner<'_, '_, '_>,
               command_id,
               source|
               -> TestResult<(Option<UseOutcome>, u64)> {
            let intent = UseIntent {
                // The route has resolved the handle to `source`.
                target: UseTarget::Item(NonZeroU64::new(1).ok_or("handle")?),
                use_with: Some(caster),
                use_with_map_item: None,
                use_with_position: None,
            };
            let command = UseCommand {
                game_session_id: session,
                command_id,
                item_fence: Some(fence),
            };
            Ok(observe_passes(
                owner.use_rune_from_memory(actor, command, &intent, source, true, false),
            )
            .await)
        };
    let item = CarriedRuneSource::Item(RUNES);

    // One stored cast shows the memory its caster, as in `cast_from_memory`.
    prove(owner).await?;
    let _ = owner.states.owner_copies.note(session);
    prove(owner).await?;
    assert!(rune(owner, 1, item).await?.0.is_none(), "unknown caster");
    let light_healing = (1..=owner.spells.source_len())
        .filter_map(|index| u32::try_from(index).ok().and_then(NonZeroU32::new))
        .find(|index| {
            owner
                .spells
                .indexed(*index)
                .is_some_and(|spell| spell.name == "Light Healing")
        })
        .ok_or("Light Healing")?;
    let cast = owner
        .cast_spell_completion(
            actor,
            session,
            2,
            SpellCastIntent {
                spell: light_healing,
                target: SpellTarget::None,
                aim_at_target: false,
            },
        )
        .await
        .ok_or("completion")?;
    assert_eq!(cast.disposition, SpellCastDisposition::Cast);
    let stored_casts = receipts(h).await?;
    owner.clock_origin -= Duration::from_secs(5);
    read_ground(owner, (actor, session)).await?;
    if !list {
        assert!(rune(owner, 3, item).await?.0.is_none(), "as before");
        assert_eq!(stored(h).await?, (3, 0));
        return behind_a_busy_holder(h, owner, (actor, session, fence), caster).await;
    }
    let journal = std::sync::Arc::clone(owner.states.journal.get().ok_or("the list is on")?);
    owner.record_positions(&journal).await;
    let saved = SaveSession::of(&fence);
    let left = || -> TestResult<u32> {
        let carried = journal.carried(saved).ok_or("memory knows the items")?;
        let bag = carried.backpack.as_ref().ok_or("main backpack")?;
        Ok(bag
            .entries
            .iter()
            .find(|entry| entry.item.item_instance_id == RUNES)
            .map_or(0, |entry| entry.item.quantity))
    };

    // The first one reads what is carried, once for the session. The effect and the charge are
    // there at once, and nothing of them is stored.
    let before = health(owner, actor, session).await?;
    let (first, passes) = rune(owner, 3, item).await?;
    assert_eq!(
        first.ok_or("memory")?.disposition,
        UseDisposition::Committed
    );
    assert_eq!(passes, 1, "the carried items");
    assert_eq!(left()?, 2);
    let healed = health(owner, actor, session).await?;
    assert!(healed > before);
    assert_eq!(stored(h).await?, (3, 0));
    assert_eq!(receipts(h).await?, stored_casts);

    // Its answer was lost, and the next one is too early. Neither takes a rune.
    let (again, passes) = rune(owner, 3, item).await?;
    assert_eq!(
        again.ok_or("memory")?.disposition,
        UseDisposition::Committed
    );
    assert_eq!(passes, 0);
    let (early, passes) = rune(owner, 4, item).await?;
    assert_eq!(
        early.ok_or("memory")?.disposition,
        UseDisposition::Exhausted
    );
    assert_eq!(passes, 0);
    assert_eq!(left()?, 2);
    assert_eq!(health(owner, actor, session).await?, healed);

    // The hotkey takes the second one out of the same stack before the first is saved.
    owner.clock_origin -= Duration::from_secs(5);
    read_ground(owner, (actor, session)).await?;
    let (second, passes) = rune(owner, 5, CarriedRuneSource::Definition(hotkey)).await?;
    assert_eq!(
        second.ok_or("memory")?.disposition,
        UseDisposition::Committed
    );
    assert_eq!(passes, 0, "nothing is read or written for it");
    assert_eq!(left()?, 1);
    assert_eq!(
        stored(h).await?,
        (3, 0),
        "a process that ends now loses both"
    );

    // The end of the session saves both charges, each once.
    let stop = CancellationToken::new();
    let (end, released) = tokio::join!(owner.run_list_saver(&stop), async {
        let left = owner.leave_list([fence], Duration::from_secs(20)).await;
        let released = left.is_some();
        drop(left);
        stop.cancel();
        released
    });
    assert!(released, "every charge is saved");
    assert_eq!(end, RunEnd::Saved);
    assert_eq!(stored(h).await?, (1, 2));
    assert_eq!(receipts(h).await?, stored_casts);
    Ok(())
}
