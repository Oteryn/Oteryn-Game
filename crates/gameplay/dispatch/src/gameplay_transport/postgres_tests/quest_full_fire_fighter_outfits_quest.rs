//! Owner-selected Gnomadness trial (QENGINE2-CONTRACT-NOTES.md:897), then
//! the two tradeable Magma Bubble drops in Fandom's axe-first order.
use super::fixture::{Harness, debug, id};
use super::qengine_rewards_fixtures::wire_reward;
use super::qengine_voucher_stories_fixtures::{mask, quantity, use_native};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    native_kills::COUNTERS, reward_callbacks, world_callbacks::Position,
};
use oteryn_protocol_oteryn::{npc_service::NpcIntentDisposition, world_object::UseDisposition};
use std::time::Instant;

const NAME: &str = "fire_fighter_outfits_full_journey";
const QUEST: &str = "oteryn:quest.fire_fighter_outfits_quest";
const OUTFIT: &str = "oteryn:outfit.fire_fighter";
const FRIENDLY_FIRE: &str = "oteryn:achievement/friendly_fire";
const AXE: u16 = 39544;
const FLAME: u16 = 39545;

fn contact(
    callbacks: &[reward_callbacks::RewardCallback],
) -> TestResult<(Position, &reward_callbacks::RewardCallback)> {
    let start = callbacks
        .iter()
        .find(|c| c.quest == QUEST && c.outfit.is_none())
        .ok_or("trial")?;
    let record =
        super::npc_placement_fixtures::published(&start.npc)?.ok_or("Gnomadness placement")?;
    let cell = &record["cell"];
    Ok((
        Position {
            x: u16::try_from(cell["x"].as_u64().ok_or("x")?)?,
            y: u16::try_from(cell["y"].as_u64().ok_or("y")?)?,
            floor: -i8::try_from(cell["floor"].as_u64().ok_or("floor")?)?,
        },
        start,
    ))
}

#[test]
fn fire_fighter_outfits_full_journey() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            let callbacks = reward_callbacks::load()?;
            let (at, trial) = contact(&callbacks)?;
            super::quest_world_callbacks_fixtures::scenario::quest_npc_scenario(
                at,
                trial.minimum_level,
                true,
                16,
                |owner, admitted, h| Box::pin(play(owner, admitted, h)),
            )
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn progress(h: &Harness, track: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE quest_key=$1 AND track_key=$2 AND character_id=encode($3,'hex')::uuid")
        .bind(QUEST).bind(track).bind(id(41).as_slice()).fetch_optional(&h.pool).await?.unwrap_or_default())
}

async fn awards(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
    )
    .bind(FRIENDLY_FIRE)
    .fetch_one(&h.pool)
    .await?)
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let callbacks = reward_callbacks::load()?;
    let (at, start) = contact(&callbacks)?;
    let base = callbacks
        .iter()
        .find(|c| c.quest == QUEST && c.outfit.is_some())
        .ok_or("report")?;
    let counter = COUNTERS
        .iter()
        .find(|c| c.quest == QUEST)
        .ok_or("trial counter")?;
    assert_eq!(start.minimum_level, Some(250));
    assert!(start.requires_premium && base.requires_premium);
    assert_eq!(base.minimum_level, start.minimum_level);
    assert_eq!(start.npc, "oteryn:npc.gnomadness");
    assert_eq!(counter.creature, "oteryn:creature.lava_lurker");
    assert_eq!(counter.maximum, 10);
    let mut selected = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    selected.extend([3, 4, 6, 11, 15, 18, 25]);
    selected.sort_unstable();
    selected.dedup();
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(&offered, &selected)
            .ok_or("trial capabilities")?;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native gameplay")?;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    let [npc] =
        super::classic_quests_fixtures::install_positions(owner, admitted, [&start.npc], [at])
            .await?;
    assert_eq!(progress(h, counter.gate).await?, 0);
    assert_eq!(
        wire_reward(owner, admitted, npc, start, true).await?.0,
        NpcIntentDisposition::Ok
    );
    assert_eq!(progress(h, counter.gate).await?, 1);
    assert_eq!(progress(h, counter.track).await?, 0);
    for count in 1..=counter.maximum {
        if count == counter.maximum {
            assert_eq!(
                wire_reward(owner, admitted, npc, base, false).await?.0,
                NpcIntentDisposition::Rejected
            );
            assert_eq!(progress(h, counter.gate).await?, 1);
        }
        super::creature_death_fixtures::death(
            owner,
            admitted,
            counter.creature,
            20000 + u64::try_from(count)?,
        )
        .await?;
        assert_eq!(progress(h, counter.track).await?, count);
    }
    assert_eq!(
        wire_reward(owner, admitted, npc, base, true).await?.0,
        NpcIntentDisposition::Ok
    );
    assert_eq!(progress(h, counter.gate).await?, 2);
    mask(owner, admitted, OUTFIT, 0).await?;
    assert_eq!(
        wire_reward(owner, admitted, npc, base, false).await?.0,
        NpcIntentDisposition::Rejected
    );
    assert_eq!(awards(h).await?, 0);

    for (item, addons) in [(AXE, 1), (FLAME, 3)] {
        assert_eq!(quantity(h, item).await?, 0);
        let death = win_drop(owner, admitted, item).await?;
        collect(owner, admitted, h, death, item).await?;
        assert_eq!(quantity(h, item).await?, 1);
        use_native(owner, admitted, item, UseDisposition::Committed).await?;
        assert_eq!(quantity(h, item).await?, 0);
        mask(owner, admitted, OUTFIT, addons).await?;
        assert_eq!(awards(h).await?, i64::from(addons == 3));
    }
    eprintln!(
        "Verified trial, both Magma Bubble loot rolls, consumed axe and flame, Friendly Fire"
    );
    Ok(())
}

// As in gem_atelier_drops, vary only the encounter actor identity. The live
// kill queue must independently settle the predicted drop for that death.
async fn win_drop(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    item: u16,
) -> TestResult<[u8; 16]> {
    use crate::durability::boss_encounter::reward_chest::scoped_death_id;
    use crate::foundation::{CommandId, CommandRef, MovementLocalPosition};
    use crate::gameplay_transport::kill_reward::{KillSink, record_creature_kill};
    use oteryn_gameplay_encounters::bosses::reward_chest::{
        FrozenBossContribution, RewardParticipation, contribution_loot_factors,
    };
    const BOSS: &str = "oteryn:creature.magma_bubble";
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native gameplay")?;
    let row = native.reward_table().row(BOSS).map_err(debug)?;
    let table = row
        .loot_table_ref
        .as_ref()
        .ok_or("Magma Bubble loot reference")?;
    let key = format!("oteryn:item.tibia.i{item}");
    let actor = admitted.runtime_actor.ok_or("player")?;
    let session = admitted.game_session_id;
    owner.refresh_quest_session(session, false).await;
    assert!(owner.refresh_source_party_presence(actor, session).await);
    let queue = owner.states.attack.lock().await.kills().clone();
    let (target, death) = {
        let mut runtime = owner.runtime.lock().await;
        let policy = runtime.companion_policy(BOSS).map_err(debug)?;
        assert_eq!(policy.reward_boss, Some(true));
        let at = runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        let lease = runtime
            .bound_attacker_lease(actor, session)
            .map_err(debug)?;
        let character = *lease.character_id().as_bytes();
        let factor = contribution_loot_factors(&[FrozenBossContribution {
            character,
            contribution: RewardParticipation {
                damage_dealt: u64::try_from(policy.maximum_health)?,
                damage_received: 0,
                healing_others: 0,
            },
        }])[0];
        let mut selected = None;
        for _ in 0..10000 {
            let boss = runtime
                .admit_encounter_actor(
                    BOSS,
                    policy.maximum_health,
                    MovementLocalPosition { x: at.x + 1, ..at },
                )
                .map_err(debug)?;
            let death = scoped_death_id(
                boss.runtime_scope(),
                boss.scope_generation().get(),
                boss.actor_local_id(),
                boss.actor_local_generation(),
            );
            let plan = oteryn_gameplay_items::loot_plan::plan_boss_loot(
                death,
                character,
                table,
                &row.loot_table,
                factor,
                true,
            )?;
            if plan.entries.iter().any(|e| e.item.production_key == key) {
                selected = Some((boss, death));
                break;
            }
            runtime.remove_encounter_actor(boss).map_err(debug)?;
        }
        let (target, death) = selected.ok_or("no positive Magma Bubble drop")?;
        runtime
            .install_creature_policy(target, BOSS)
            .map_err(debug)?;
        let observed = owner.owner_now();
        let now = observed.get() / 1000;
        runtime
            .borrow_exact_actor_commit_at(now)
            .commit_damage_for_bound_attacker(
                target,
                actor,
                CommandRef::new(session, CommandId::new(u64::from(item)).map_err(debug)?),
                0,
                crate::foundation::OwnerDamageCommand {
                    target: BOSS.as_bytes(),
                    occurrence: session.as_bytes(),
                    binding: b"fire-fighter-drop",
                    damage: policy.maximum_health,
                },
            )
            .map_err(debug)?;
        record_creature_kill(
            &mut runtime,
            KillSink {
                prey: None,
                activity: &[],
                queue: &queue,
                rewards: native.reward_table(),
                charms: None,
            },
            target,
            crate::combat::CapturedRewardPrincipal {
                character: lease.character_id(),
                lease_generation: lease.generation(),
                session,
                actor,
            },
            now,
            Some(observed),
        );
        (target, death)
    };
    super::creature_death_fixtures::drain_deaths(owner, admitted, &[target]).await?;
    Ok(death)
}

// Exercise the production personal chest owner as in boss_activity/rewards.rs.
// The fixture supplies the chest location, never an entitlement or inventory row.
async fn collect(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    death: [u8; 16],
    item: u16,
) -> TestResult {
    use crate::durability::reward_claim_mint::boss_reward::{
        BossRewardCollectRequest, BossRewardCollectionStatus, BossRewardSelection,
    };
    use crate::foundation::{CommandId, CommandRef};
    use oteryn_protocol_oteryn::boss_rewards::{
        COMMAND_TYPE_BOSS_REWARD_TAKE, TakeRequest, encode_take_request,
    };
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native gameplay")?;
    let ordinal: i32 = sqlx::query_scalar(
        "SELECT item_ordinal FROM game_boss_reward_items
         WHERE death_id=encode($1,'hex')::uuid AND definition_production_key=$2
         AND collected_transaction_id IS NULL ORDER BY item_ordinal LIMIT 1",
    )
    .bind(death.as_slice())
    .bind(format!("oteryn:item.tibia.i{item}"))
    .fetch_one(&h.pool)
    .await?;
    let ordinal = u16::try_from(ordinal)?;
    let mut intent = COMMAND_TYPE_BOSS_REWARD_TAKE.to_be_bytes().to_vec();
    intent.extend_from_slice(&encode_take_request(&TakeRequest { death, ordinal }).map_err(debug)?);
    let request = BossRewardCollectRequest {
        command: CommandRef::new(
            admitted.game_session_id,
            CommandId::new(50000 + u64::from(item)).map_err(debug)?,
        ),
        selection: BossRewardSelection::Item { death, ordinal },
        intent,
        source_placement: "oteryn:reward-chest.fire_fighter_fixture".into(),
        content_revision: format!(
            "sha256:{}",
            native
                .source_digest()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        ),
        ruleset_revision: crate::interaction_chest_use::entry_chest::RULESET_REVISION.into(),
        sim_revision: crate::interaction_chest_use::entry_chest::SIM_REVISION.into(),
    };
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("collection lane")?;
    let result = h
        .root
        .collect_boss_rewards(
            &permit,
            owner.character,
            owner.holder,
            admitted.item_fence.ok_or("item fence")?,
            request,
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            false,
        )
        .await?
        .ok_or("chest collection")?;
    assert_eq!(
        (result.status, result.moved, result.remaining),
        (BossRewardCollectionStatus::Collected, 1, 0)
    );
    Ok(())
}
