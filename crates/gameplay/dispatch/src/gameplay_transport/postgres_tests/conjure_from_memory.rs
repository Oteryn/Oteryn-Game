//! Conjured runes come out of the memory of the Channel: no holder pass, and the reagent and the
//! made runes are saved once, with the list.
use super::death_ml_loss_composed_fixtures::current_fence;
use super::full_world_support::*;
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::memory_cast_fixtures::{Owner, prove, read_ground, receipts, store_druid};
use crate::durability::channel_batch::SaveSession;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::{observe_passes, with_single_stalled_commit_response};
use crate::gameplay_transport::actor_spell::SpellCastOutcome;
use crate::gameplay_transport::channel_journal::RunEnd;
use crate::spell::Vocation;
use crate::spell::cast::CharacterCastFacts;
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use std::num::NonZeroU32;

const BLANK: &str = "oteryn:item.tibia.i3147";
const HEALING_RUNE: &str = "oteryn:item.tibia.i3152";
/// Stored item identities are UUIDv7.
const BLANKS: [u8; 16] = [
    0xA6, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 0xA6,
];

#[test]
fn a_conjured_rune_makes_no_pass_postgres() -> TestResult {
    run_case("conjure-from-memory", true)
}

#[test]
fn without_the_list_every_conjured_rune_is_stored_postgres() -> TestResult {
    run_case("conjure-without-the-list", false)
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
        "conjure_from_memory",
        actor_capacity: 4,
        cast_facts: CharacterCastFacts {
            vocation: Vocation::Druid,
            level: 25,
            max_mana: 1000,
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
            store_druid(&h, 0).await?;
            store_blanks(&h).await?;
            {
                let stored = h
                    .root
                    .read_character_build_state(owner.character, fence.character_id)
                    .await
                    .map_err(debug)?;
                let formula = native.training_formula().ok_or("formula")?;
                let runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                assert!(states.load_owned_build(&runtime, actor, session, &stored));
                states
                    .get_mut(&runtime, actor, session)
                    .ok_or("caster")?
                    .enable_owned_training(&stored, formula)
                    .map_err(debug)?;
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
            let outcome = exercise(&h, &mut owner, (actor, session, fence), list).await;
            drop(owner);
            drop(authority);
            drop(seal);
            // A failed check still removes its database.
            h.cleanup().await?;
            outcome
        }
    )
}

/// Four blank runes behind the gold in the main backpack.
async fn store_blanks(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let placed = sqlx::query(
        "WITH rune AS (INSERT INTO game_item_instances(item_instance_id,world_id,\
         definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,\
         minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,\
         'definition-r1',4,1,game_character_uuid_v7()) RETURNING item_instance_id) \
         INSERT INTO game_item_container_entries(character_id,world_id,parent_item_instance_id,\
         item_instance_id,placement_ordinal,placed_transaction_id) \
         SELECT bag.character_id,bag.world_id,bag.item_instance_id,rune.item_instance_id,50,\
         game_character_uuid_v7() FROM rune, game_item_container_slots bag \
         WHERE bag.character_id=encode($4,'hex')::uuid",
    )
    .bind(BLANKS.as_slice())
    .bind(id(42).as_slice())
    .bind(BLANK)
    .bind(id(41).as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(placed.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

/// The stored blank and finished runes, and the number of their stacks.
async fn stored(h: &Harness) -> TestResult<((i64, i64), (i64, i64))> {
    let mut found = [(0, 0); 2];
    for (found, key) in found.iter_mut().zip([BLANK, HEALING_RUNE]) {
        *found = sqlx::query_as(
            "SELECT coalesce(sum(quantity),0)::bigint,count(*) FROM game_item_instances \
             WHERE definition_production_key=$1 AND lifecycle=1",
        )
        .bind(key)
        .fetch_one(&h.pool)
        .await?;
    }
    Ok((found[0], found[1]))
}

async fn exercise(
    h: &Harness,
    owner: &mut Owner<'_, '_, '_>,
    (actor, session, fence): (ExactActorRef, GameSessionId, CurrentCharacterItemFence),
    list: bool,
) -> TestResult {
    let named = |owner: &Owner<'_, '_, '_>, name: &str| {
        (1..=owner.spells.source_len())
            .filter_map(|index| u32::try_from(index).ok().and_then(NonZeroU32::new))
            .find(|index| {
                owner
                    .spells
                    .indexed(*index)
                    .is_some_and(|spell| spell.name == name)
            })
            .ok_or("indexed spell")
    };
    let light_healing = named(owner, "Light Healing")?;
    let conjure = named(owner, "Intense Healing Rune")?;
    let cast =
        async |owner: &Owner<'_, '_, '_>, command, spell| -> TestResult<(SpellCastOutcome, u64)> {
            let (outcome, passes) = observe_passes(owner.cast_spell_completion(
                actor,
                session,
                command,
                SpellCastIntent {
                    spell,
                    target: SpellTarget::None,
                    aim_at_target: false,
                },
            ))
            .await;
            Ok((outcome.ok_or("completion")?, passes))
        };

    // One stored cast shows the memory its caster, as in `cast_from_memory`.
    prove(owner).await?;
    let _ = owner.states.owner_copies.note(session);
    prove(owner).await?;
    let (first, _) = cast(owner, 1, light_healing).await?;
    assert_eq!(first.disposition, SpellCastDisposition::Cast);
    owner.clock_origin -= Duration::from_secs(5);
    read_ground(owner, (actor, session)).await?;
    if !list {
        let (made, passes) = cast(owner, 2, conjure).await?;
        assert_eq!(made.disposition, SpellCastDisposition::Cast);
        assert!(passes > 0, "as before");
        assert_eq!(stored(h).await?, ((3, 1), (1, 1)));
        assert_eq!(receipts(h).await?, 2);
        return Ok(());
    }
    let journal = std::sync::Arc::clone(owner.states.journal.get().ok_or("the list is on")?);
    owner.record_positions(&journal).await;
    let saved = SaveSession::of(&fence);
    // The blank and the finished runes that the player sees.
    let carried = || -> TestResult<(u32, u32)> {
        let carried = journal.carried(saved).ok_or("memory knows the items")?;
        let bag = carried.backpack.as_ref().ok_or("main backpack")?;
        let count = |key| {
            bag.entries
                .iter()
                .filter(|entry| entry.item.definition.production_key == key)
                .map(|entry| entry.item.quantity)
                .sum()
        };
        Ok((count(BLANK), count(HEALING_RUNE)))
    };

    // The first one reads what is carried, once for the session. The rune is there at once, and
    // nothing of it is stored.
    let (made, passes) = cast(owner, 2, conjure).await?;
    assert_eq!(made.disposition, SpellCastDisposition::Cast);
    assert_eq!(passes, 1, "the carried items");
    assert_eq!(carried()?, (3, 1));
    assert_eq!(stored(h).await?, ((4, 1), (0, 0)));

    // Its answer was lost, and the next one is too early. Neither takes a blank rune.
    let (again, passes) = cast(owner, 2, conjure).await?;
    assert_eq!(again.disposition, SpellCastDisposition::Cast);
    assert_eq!(passes, 0);
    let (early, passes) = cast(owner, 3, conjure).await?;
    assert_eq!(early.disposition, SpellCastDisposition::CoolingDown);
    assert_eq!(passes, 0);
    assert_eq!(carried()?, (3, 1));

    // The second rune joins the first one, which is not saved yet.
    owner.clock_origin -= Duration::from_secs(5);
    read_ground(owner, (actor, session)).await?;
    let (second, passes) = cast(owner, 4, conjure).await?;
    assert_eq!(second.disposition, SpellCastDisposition::Cast);
    assert_eq!(passes, 0, "nothing is read or written for it");
    assert_eq!(carried()?, (2, 2));
    assert_eq!(
        stored(h).await?,
        ((4, 1), (0, 0)),
        "a process that ends now loses both"
    );
    assert_eq!(receipts(h).await?, 1);

    // The end of the session saves both. The answer to the first COMMIT is lost, and the repeat
    // finds what was saved.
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
    assert!(lost, "a save reached COMMIT");
    assert!(released, "every rune is saved");
    assert_eq!(end, RunEnd::Saved);
    assert_eq!(stored(h).await?, ((2, 1), (2, 1)));
    assert_eq!(receipts(h).await?, 3);
    Ok(())
}
