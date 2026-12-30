use super::arena_match_fixtures::fixture as arena_fixture;
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::arena_match::donor;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{AdmittedSession, FirstEntryOutcome};
use oteryn_gameplay_quests::quest::{arena_completion, loader};
use oteryn_protocol_oteryn::arena::{self as wire, ArenaAction as A, ArenaDisposition as D};
use std::time::{Duration, Instant};

const NAME: &str = "barbarian_arena_three_circuits";

#[test]
fn barbarian_arena_three_circuits() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, journey);
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    action: A,
) -> TestResult<wire::ArenaResult> {
    let id = admitted.continuity.next_command_id;
    let (status, bytes) = super::guild_wire_fixtures::exchange(
        owner,
        admitted,
        id,
        wire::COMMAND_TYPE_ARENA_MATCH,
        &wire::encode_match_request(action).map_err(debug)?,
    )
    .await?;
    assert_eq!(status, oteryn_protocol_oteryn::CommandStatus::Accepted);
    wire::decode_match_result(&bytes).map_err(debug)
}

fn journey() -> TestResult {
    run(async move |admin| {
        let harness = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
        super::reset();
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let active = controller.active().ok_or("active generation")?;
        let native = active.native_gameplay().ok_or("native content")?;
        let (bytes, pins) = arena_fixture::bundle(native)?;
        let world = arena_fixture::boot_world(&deps, native, &bytes, &pins)?;
        arena_fixture::runtime(&mut deps, active, &pin, &world)?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();

        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6, 17, 170])
                .ok_or("arena capability")?;
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(debug)?
            .ok_or("current arena fence")?;
        admitted.item_fence = Some(fence.item_fence());

        // The arena fixture places a trained knight at the JSON entrance on walkable
        // tiles. Carry two crystal coins and a sword for the three paid circuits.
        super::item_look_fixtures::seed_main_backpack(&harness, &[("oteryn:item.tibia.i3043", 2)])
            .await?;
        {
            let runtime = deps.runtime.lock().await;
            owner
                .states
                .spell_states
                .lock()
                .await
                .initialize(
                    &runtime,
                    deps.actor,
                    admitted.game_session_id,
                    crate::spell::cast::CharacterCastFacts {
                        vocation: crate::spell::Vocation::Knight,
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now(),
                )
                .ok_or("spell initialization")?;
        }
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
                .bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(active.identity().server_artifact_digest().as_slice())
                .bind(active.identity().client_artifact_digest().as_slice())
                .bind(world.frame_binding_digest(deps.admitted.world_id).as_slice())
                .execute(&harness.pool).await?;
        arena_fixture::equip_sword(&harness).await?;
        owner.admit_progression_session(&mut admitted).await;
        arena_fixture::train_character(&owner, admitted.game_session_id).await?;
        let build = owner
            .root
            .read_character_build_state(&authority, fence.character_id)
            .await?;
        {
            let runtime = deps.runtime.lock().await;
            assert!(owner.states.spell_states.lock().await.load_owned_build(
                &runtime,
                deps.actor,
                admitted.game_session_id,
                &build,
            ));
        }
        let rule = arena_completion::rule()?;
        owner.quest_catalogue = Some(std::sync::Arc::new(
            loader::load_embedded_quest_state("content-1")
                .map_err(debug)?
                .catalogue()
                .clone(),
        ));
        // Only the earlier quest is prepared, via the fenced prerequisite writer.
        super::questpc7_eligibility_fixtures::complete_parent_key(
            &mut owner,
            &admitted,
            &rule.prerequisite,
        )
        .await?;
        use crate::gameplay_transport::spell_premium_coordinator::{
            SpellPremiumCoordinator, purchase_fixture,
        };
        let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
        harness
            .root
            .latch_premium_activation(
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await
            .map_err(debug)?;
        let premium = SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(harness.root.clone()),
        );
        owner.premium_coordinator = Some(&premium);
        owner.admit_premium(id(40), admitted.game_session_id);
        let access: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../../content/encounters/arenas/svargrond-access.json"
        ))?;
        let trophy = u8::try_from(access["award_category"].as_u64().ok_or("award category")?)?;
        let award = access["award"].as_str().ok_or("award inscription")?;
        let character: String = sqlx::query_scalar(
            "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .fetch_one(&harness.pool)
        .await?;
        for (index, opponents) in donor::OPPONENTS.iter().enumerate() {
            let rank = u8::try_from(index + 1)?;
            let entered = command(&owner, &mut admitted, A::Enter).await?;
            assert_eq!(entered.disposition, D::Applied);
            assert_eq!(
                (
                    entered.state.active_rank,
                    entered.state.pit,
                    entered.state.phase
                ),
                (rank, 1, 1)
            );
            assert_eq!(entered.state.remaining_seconds, donor::PIT_SECONDS);
            let fees: Vec<i64> = sqlx::query_scalar(
                "SELECT fee_gold_units FROM game_item_fee_burns
                 WHERE cause_kind=17 ORDER BY fee_gold_units",
            )
            .fetch_all(&harness.pool)
            .await?;
            assert_eq!(
                fees,
                donor::FEES[..=index]
                    .iter()
                    .copied()
                    .map(i64::try_from)
                    .collect::<Result<Vec<_>, _>>()?
            );
            let prize = A::ClaimReward {
                rank,
                category: 3,
                choice: 1,
            };
            assert_eq!(
                command(&owner, &mut admitted, prize).await?.disposition,
                D::WrongState
            );
            for (n, name) in opponents.iter().enumerate() {
                let pit = u8::try_from(n + 1)?;
                let target = {
                    let runtime = deps.runtime.lock().await;
                    let here = runtime
                        .read_actor_position(deps.actor)
                        .map_err(debug)?
                        .position();
                    assert_eq!((here.x, here.y), donor::CENTERS[n]);
                    let key = format!("oteryn:creature.{name}");
                    let live = runtime.live_creatures_with_key(|candidate| candidate == key);
                    let [target] = live.as_slice() else {
                        return Err(format!("expected one live {name}").into());
                    };
                    *target
                };
                arena_fixture::fight(&mut owner, &mut admitted, deps.actor, target).await?;
                owner.clock_origin -= Duration::from_secs(3);
                owner.drain_monster_melee().await;
                let won = command(&owner, &mut admitted, A::Status).await?;
                assert_eq!(
                    (won.state.active_rank, won.state.pit, won.state.phase),
                    (rank, pit, 2),
                    "{name}"
                );
                let next = command(&owner, &mut admitted, A::Advance).await?;
                assert_eq!(next.disposition, D::Applied, "{name}");
                if n + 1 < opponents.len() {
                    assert_eq!((next.state.pit, next.state.phase), (pit + 1, 1));
                } else {
                    assert_eq!(
                        (next.state.pit, next.state.phase, next.state.completed_rank),
                        (0, 3, rank)
                    );
                }
            }
            let room = deps
                .runtime
                .lock()
                .await
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position();
            assert_eq!((room.x, room.y, room.floor), donor::REWARD_ROOM);
            let victories: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_arena_victories WHERE rank=$1")
                    .bind(i16::from(rank))
                    .fetch_one(&harness.pool)
                    .await?;
            assert_eq!(victories, i64::try_from(opponents.len())?);
            let achievements: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
            )
            .bind(donor::ACHIEVEMENTS[index])
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(achievements, 1);
            for category in [3, trophy] {
                let claim = A::ClaimReward {
                    rank,
                    category,
                    choice: 1,
                };
                let expected = donor::reward(rank, category, 1).ok_or("arena prize")?;
                assert!(expected.contents.is_empty());
                let granted = command(&owner, &mut admitted, claim).await?;
                assert_eq!(granted.disposition, D::Applied, "{claim:?}");
                let replay = command(&owner, &mut admitted, claim).await?;
                assert_eq!(replay.disposition, D::AlreadyClaimed);
                assert_eq!(replay.state.claimed_masks, granted.state.claimed_masks);
                let claims: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM game_reward_claims WHERE claim_production_key=$1",
                )
                .bind(donor::claim_key(rank, category))
                .fetch_one(&harness.pool)
                .await?;
                assert_eq!(claims, 1);
                let items: Vec<(i64, Option<String>)> = sqlx::query_as(
                    "SELECT i.quantity,t.text FROM game_item_instances i
                     LEFT JOIN game_item_texts t USING(item_instance_id)
                     WHERE i.definition_production_key=$1 AND i.lifecycle=1",
                )
                .bind(format!("oteryn:item.tibia.i{}", expected.root))
                .fetch_all(&harness.pool)
                .await?;
                let inscription = (category == trophy).then(|| award.replace("{}", &character));
                assert_eq!(items, [(1, inscription)]);
                let completed: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM game_character_quest_receipts
                     WHERE quest_key=$1 AND completes",
                )
                .bind(arena_completion::QUEST)
                .fetch_one(&harness.pool)
                .await?;
                assert_eq!(
                    completed,
                    i64::from(rank == rule.completed_rank && category == trophy)
                );
            }
            assert_eq!(
                command(&owner, &mut admitted, A::Leave).await?.state.phase,
                0
            );
        }
        let complete: bool = sqlx::query_scalar(
            "SELECT completed_character_revision IS NOT NULL
             FROM game_character_quest_states WHERE quest_key=$1",
        )
        .bind(arena_completion::QUEST)
        .fetch_one(&harness.pool)
        .await?;
        assert!(complete);
        for stage in &rule.stages {
            let value: i64 = sqlx::query_scalar(
                "SELECT value FROM game_character_quest_tracks WHERE quest_key=$1 AND track_key=$2",
            )
            .bind(arena_completion::QUEST)
            .bind(&stage.track)
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(value, stage.goal, "{}", stage.track);
        }
        eprintln!(
            "{} PostgreSQL verified all victories, rewards and completion",
            arena_completion::QUEST
        );
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        Ok(())
    })
}
