//! Fiend Slayer starts with no parent progress. Stage each hard-mode boss at
//! the lethal swing, then earn the key, claim a chest and play the outfit programme.
use super::classic_quests_fixtures::install_above;
use super::fixture::{Harness, debug};
use super::quest_container_chests_fixtures::forgemaster;
use super::quest_world_callbacks_fixtures::scenario::quest_npc_scenario;
use super::questpc7_outfit_items_fixtures::{quantity, talk, use_token};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::foundation::{CommandId, CommandRef, OwnerDamageCommand};
use crate::gameplay_transport::{
    connection::{FreshAdmissionAuthority, UseCommand},
    grizzly_kills,
    kill_reward::{self, KillSink, TakeOutcome},
};
use oteryn_gameplay_quests::quest::{
    reward_callbacks::{self, RewardCallback},
    source_deaths,
    world_callbacks::Position,
};
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition::{Ok as Accepted, Rejected},
    world_object::{UseDisposition, WorldObjectTarget},
};
use std::time::Instant;

const NAME: &str = "fiend_slayer_outfits_journey";

#[test]
fn fiend_slayer_outfits_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            let callbacks = reward_callbacks::load()?;
            let requirements = stage(&callbacks, "commission")?
                .requirements
                .as_ref()
                .ok_or("requirements")?;
            assert!(requirements.premium);
            quest_npc_scenario(
                chest()?.0,
                Some(requirements.min_level),
                requirements.premium,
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

fn stage<'a>(callbacks: &'a [RewardCallback], suffix: &str) -> TestResult<&'a RewardCallback> {
    let key = format!("oteryn:quest-reward/questpc7-fiend-{suffix}");
    callbacks
        .iter()
        .find(|c| c.key == key)
        .ok_or_else(|| key.into())
}

const CHEST_REWARD: &str = "oteryn:quest-reward/nrwicked-forgemaster-57244";

fn item_id(key: &str) -> TestResult<u32> {
    Ok(key
        .strip_prefix("oteryn:item.tibia.i")
        .ok_or("item id")?
        .parse()?)
}

fn chest() -> TestResult<(Position, u8)> {
    let claims: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/interactions/reward_claims/nrwicked-native.json"
    ))?;
    let binding = &claims["records"][0]["definition"]["placements"]
        .as_array()
        .ok_or("choices")?
        .iter()
        .find(|p| p["reward_callback"] == CHEST_REWARD)
        .ok_or("inferniarch slayer chest")?["source_binding"];
    let at = &binding["project_position"];
    Ok((
        Position {
            x: serde_json::from_value(at["x"].clone())?,
            y: serde_json::from_value(at["y"].clone())?,
            floor: -serde_json::from_value::<i8>(at["z"].clone())?,
        },
        serde_json::from_value(binding["native_entry_ordinal"].clone())?,
    ))
}

// Use the encounter owner's admission and damage-share checks on each fresh
// boss, here the Enraged Arbaziloth. The parent lever, combat phases and cooldown are outside
// this outfit case. No kill counter or quest transition is supplied by the test.
pub(super) async fn victory(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    creature: &str,
    command: u64,
) -> TestResult {
    let session = a.game_session_id;
    let actor = a.runtime_actor.ok_or("hunter")?;
    owner.refresh_quest_session(session, false).await;
    assert!(owner.refresh_source_party_presence(actor, session).await);
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let queue = owner.states.attack.lock().await.kills().clone();
    let observed = owner.owner_now();
    let now = observed.get() / 1000;
    let (taken, entry) = {
        let mut runtime = owner.runtime.lock().await;
        let participants =
            oteryn_gameplay_dispatch_quests::gameplay_transport::grizzly_kills::capture_encounter_admission(&owner.quests(), &runtime, &[(actor, session)])
                .map_err(debug)?;
        let lease = runtime
            .bound_attacker_lease(actor, session)
            .map_err(debug)?;
        let mut at = runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        at.x -= 1;
        let health = runtime
            .companion_policy(creature)
            .map_err(debug)?
            .maximum_health;
        let target = runtime
            .admit_encounter_actor(creature, health, at)
            .map_err(debug)?;
        runtime
            .install_creature_policy(target, creature)
            .map_err(debug)?;
        runtime
            .borrow_exact_actor_commit_at(now)
            .commit_swing_damage_for_bound_attacker(
                target,
                actor,
                CommandRef::new(session, CommandId::new(command).map_err(debug)?),
                1,
                OwnerDamageCommand {
                    target: creature.as_bytes(),
                    occurrence: session.as_bytes(),
                    binding: NAME.as_bytes(),
                    damage: health,
                },
            )
            .map_err(debug)?;
        let states = owner.states.spell_states.lock().await;
        kill_reward::record_creature_kill(
            &mut runtime,
            KillSink {
                prey: Some(&states),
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
        let TakeOutcome::Taken(taken) = queue.take(session, lease.generation()) else {
            return Err("missing lethal receipt".into());
        };
        let mut entry = taken.entry().ok_or("queued death")?.clone();
        assert_eq!(entry.creature, creature);
        let credits = grizzly_kills::freeze_encounter_credit(
            &runtime,
            &states,
            creature,
            &participants,
            &entry.damage_shares,
            Some(entry.facts.death),
        );
        assert!(!credits.is_empty());
        oteryn_gameplay_dispatch_core::gameplay_transport::grizzly_kills::replace_encounter_native_credit(&mut entry, credits);
        (taken, entry)
    };
    oteryn_gameplay_dispatch_quests::gameplay_transport::quest_kills::settle(
        &owner.quests(),
        &entry,
    )
    .await
    .map_err(debug)?;
    taken.finish();
    Ok(())
}

async fn appearance(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    h: &Harness,
    outfit: &str,
    mask: u8,
) -> TestResult {
    let observed = owner
        .appearance_observation(a.runtime_actor.ok_or("actor")?, a.game_session_id, vec![])
        .await
        .ok_or("appearance")?;
    assert_eq!(
        observed
            .catalogue
            .outfits
            .iter()
            .find(|o| o.key == outfit)
            .map(|o| o.permitted_addons),
        Some(mask)
    );
    let earned: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
    )
    .bind("oteryn:achievement/fiend_slayer")
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(earned, i64::from(mask == 3));
    Ok(())
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::m39_bone_journey_fixtures::{carried, stage as stored};
    let callbacks = reward_callbacks::load()?;
    let commission = stage(&callbacks, "commission")?;
    let first = stage(&callbacks, "first-token")?;
    let second = stage(&callbacks, "second-token")?;
    let complete = stage(&callbacks, "complete")?;
    let outfit = &commission.outfit.as_ref().ok_or("base")?.outfit;
    let key = callbacks
        .iter()
        .find(|c| c.key == "oteryn:quest-reward/nrwicked-forgemaster-key")
        .ok_or("key")?;
    let track = &commission.storage[0].track;
    let claim = &commission.requires[0].track;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let world = forgemaster::production_chests(native)?;
    owner.movement_cells = std::sync::Arc::new(
        world
            .movement_cells(owner.movement_cells())
            .map_err(debug)?,
    )
    .into();
    let mut selected = a.continuity.selected_capabilities.as_slice().to_vec();
    selected.extend([3, 4, 6, 11, 15, 18, 25]);
    selected.sort_unstable();
    selected.dedup();
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    a.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(&offered, &selected)
            .ok_or("capabilities")?;
    assert!(
        owner
            .session_premium_gate(a.game_session_id)
            .await
            .premium_current()
    );
    let [npc] = install_above(owner, a, [&commission.npc]).await?;
    let mut seq = 2000;
    assert_eq!(
        talk(owner, a, npc, &mut seq, &commission.keywords[0]).await?,
        Rejected
    );
    assert_eq!(stored(h, track).await?, None);
    assert_eq!(stored(h, claim).await?, None);
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, a).await?;
    let unlock = source_deaths::rule(source_deaths::HARD_UNLOCK).ok_or("hard unlock")?;
    let [wins, door] = unlock.effects.as_slice() else {
        return Err("hard win effects".into());
    };
    let required = wins.set.ok_or("win threshold")?;
    assert_eq!(stored(h, &wins.track).await?, None);
    for win in 1..=required {
        victory(
            owner,
            a,
            source_deaths::ARBAZILOTH_ENRAGED,
            100 + u64::try_from(win)?,
        )
        .await?;
        assert_eq!(stored(h, &wins.track).await?, Some(win));
        assert_eq!(
            stored(h, &door.track).await?,
            Some(if win == required { 2 } else { 1 })
        );
        if win == 1 {
            appearance(owner, a, h, outfit, 0).await?;
        }
    }
    owner.refresh_quest_session(a.game_session_id, false).await;
    assert_eq!(
        talk(owner, a, npc, &mut seq, &key.keywords[0]).await?,
        Accepted
    );
    for effect in &key.storage {
        assert_eq!(stored(h, &effect.track).await?, Some(effect.set));
    }
    let (at, ordinal) = chest()?;
    let placement_key = oteryn_world_bundle::bundle::placement_key(at.floor, at.x, at.y, ordinal)
        .ok_or("placement")?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&placement_key.to_be_bytes());
    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fence")?;
    let result = owner
        .use_world_object(
            a.runtime_actor.ok_or("actor")?,
            UseCommand {
                game_session_id: a.game_session_id,
                command_id: seq,
                item_fence: Some(fence.item_fence()),
            },
            WorldObjectTarget {
                placement,
                expected_revision: 0,
            },
        )
        .await;
    seq += 1;
    assert_eq!(result.disposition, UseDisposition::Committed);
    assert_eq!(stored(h, claim).await?, Some(1));
    let chest_gift = callbacks
        .iter()
        .find(|c| c.key == CHEST_REWARD)
        .and_then(|c| c.give.as_ref())
        .ok_or("weapon choice")?;
    assert_eq!(
        carried(h, item_id(&chest_gift.item)?).await?,
        i64::from(chest_gift.count)
    );
    assert_eq!(
        talk(owner, a, npc, &mut seq, &commission.keywords[0]).await?,
        Accepted
    );
    assert_eq!(stored(h, track).await?, Some(0));
    appearance(owner, a, h, outfit, 0).await?;
    for (token, next, mask) in [(first, second, 1), (second, complete, 3)] {
        let gift = token.give.as_ref().ok_or("personal token")?;
        let item = item_id(&gift.item)?;
        assert_eq!(quantity(h, item).await?, 0);
        assert_eq!(
            talk(owner, a, npc, &mut seq, &token.keywords[0]).await?,
            Accepted
        );
        assert_eq!(stored(h, track).await?, Some(token.storage[0].set));
        assert_eq!(carried(h, item).await?, i64::from(gift.count));
        assert_eq!(
            talk(owner, a, npc, &mut seq, &next.keywords[0]).await?,
            Rejected
        );
        assert_eq!(stored(h, track).await?, Some(token.storage[0].set));
        use_token(owner, a, item).await?;
        assert_eq!(quantity(h, item).await?, 0);
        appearance(owner, a, h, outfit, mask).await?;
    }
    let completed = async || -> TestResult<bool> {
        Ok(sqlx::query_scalar("SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE quest_key=$1")
            .bind(&commission.quest).fetch_one(&h.pool).await?)
    };
    assert!(!completed().await?);
    assert_eq!(
        talk(owner, a, npc, &mut seq, &complete.keywords[0]).await?,
        Accepted
    );
    assert!(completed().await?);
    assert_eq!(
        talk(owner, a, npc, &mut seq, &second.keywords[0]).await?,
        Rejected
    );
    let skull = second.give.as_ref().ok_or("skull")?;
    assert_eq!(quantity(h, item_id(&skull.item)?).await?, 0);
    assert_eq!(
        talk(owner, a, npc, &mut seq, &complete.keywords[0]).await?,
        Rejected
    );
    assert_eq!(stored(h, track).await?, Some(3));
    appearance(owner, a, h, outfit, 3).await?;
    eprintln!(
        "Fiend Slayer PostgreSQL verified {required} hard kills, chest, both addons, achievement and replay"
    );
    Ok(())
}
