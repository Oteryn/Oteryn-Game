use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use super::fixture::{Harness, debug};

use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

use crate::foundation::{CommandId, CommandRef, ExactActorRef, MovementLocalPosition};

use crate::gameplay_transport::kill_reward::{DrainOutcome, KillSink};

use oteryn_gameplay_quests::quest::world_callbacks::Position;

use oteryn_protocol_oteryn::world_spatial::{COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result, encode_step_intent};

const CREATURE: &str = "oteryn:creature.corym_charlatan";

const COUNTER: &str = "oteryn:quest-progress/questpc7/hidden/kills";

const GUARDIAN: MovementLocalPosition = MovementLocalPosition { x:33080, y:32015, floor:13 };

async fn counter(owner:&ComposedFreshAdmission<'_, '_, '_>, admitted:&AdmittedSession)->TestResult<i64>{
    let f=owner.current_quest_fence(admitted.game_session_id).await.map_err(|()|"fence")?.ok_or("fence")?;
    let state=owner.root.read_character_quest_state(owner.character,f.character_id).await.map_err(debug)?;
    Ok(state.tracks().get(COUNTER).copied().unwrap_or(-1))
}

async fn guardian(owner:&ComposedFreshAdmission<'_, '_, '_>)->TestResult<Option<ExactActorRef>> {
    let runtime=owner.runtime.lock().await;
    let found:Vec<_>=runtime.positioned_melee_census().map_err(debug)?.into_iter()
        .filter(|(_,p,session)|session.is_none() && p.position()==GUARDIAN).map(|(actor,_,_)|actor).collect();
    assert!(found.len()<=1,"refresh cannot duplicate a guardian slot");
    Ok(found.first().copied())
}

async fn spawn(owner:&ComposedFreshAdmission<'_, '_, '_>, at:MovementLocalPosition)->TestResult<ExactActorRef>{
    let mut runtime=owner.runtime.lock().await;
    let policy=runtime.companion_policy(CREATURE).map_err(debug)?;
    let actor=runtime.admit_encounter_actor(CREATURE,policy.maximum_health,at).map_err(debug)?;
    runtime.install_creature_policy(actor,CREATURE).map_err(debug)?;
    Ok(actor)
}

/// Install the activated native policy table and bind the real admitted attacker.
/// This arranges runtime authority only; no quest counter, item or death is seeded.
pub(super) async fn prepare_native_hunter(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    let actor = admitted.runtime_actor.ok_or("player")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            actor,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    Ok(())
}

pub(super) async fn exercise(owner:&mut ComposedFreshAdmission<'_, '_, '_>, admitted:&mut AdmittedSession,h:&Harness)->TestResult{
    let version:String=sqlx::query_scalar("SHOW server_version").fetch_one(&h.pool).await?;
    eprintln!("QUESTPC7_NATIVE_DEATHS POSTGRES_STARTED version={version}");
    let native=owner.active_generation.and_then(|g|g.native_gameplay()).ok_or("native")?;
    native.install_companion_policies(&mut *owner.runtime.lock().await).map_err(debug)?;
    let actor=admitted.runtime_actor.ok_or("player")?;
    let fence=owner.current_quest_fence(admitted.game_session_id).await.map_err(|()|"fence")?.ok_or("fence")?;
    owner.runtime.lock().await.bind_attacker_lease(actor,admitted.game_session_id,
        crate::foundation::CharacterLease::new(crate::foundation::CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,fence.character_lease_generation).map_err(debug)?).map_err(debug)?;
    assert_eq!(counter(owner,admitted).await?,-1,"no subject progress seeds");
    assert_eq!(guardian(owner).await?,None);
    let command=admitted.continuity.next_command_id;
    let reply=super::quest_world_callbacks_fixtures::wire(owner,admitted,command,COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,encode_step_intent(StepDirection::East)).await?;
    assert_eq!(decode_step_result(&reply).map_err(debug)?,StepDisposition::Moved);
    assert_eq!(counter(owner,admitted).await?,0);
    owner.refresh_quest_session(admitted.game_session_id,false).await;
    let first=guardian(owner).await?.expect("an active objective must admit its native guardian");
    owner.refresh_quest_session(admitted.game_session_id,false).await;
    assert_eq!(guardian(owner).await?,Some(first));
    {
        let attack = owner.states.attack.lock().await;
        let refreshes = async {
            tokio::join!(
                owner.refresh_native_objective_snapshot(admitted.game_session_id),
                owner.refresh_native_objective_snapshot(admitted.game_session_id)
            )
        };
        tokio::pin!(refreshes);
        tokio::select! {
            biased;
            _ = &mut refreshes => return Err("refreshes bypassed the held attack mutex".into()),
            _ = std::future::ready(()) => {}
        }
        assert!(owner.runtime.try_lock().is_ok());
        drop(attack);
        tokio::time::timeout(std::time::Duration::from_secs(2), refreshes).await?;
    }
    // The right species outside the selected room cannot satisfy the objective.
    let outside=spawn(owner,MovementLocalPosition{x:33083,..GUARDIAN}).await?;
    lethal(owner,admitted,outside,5000).await?;
    assert_eq!(counter(owner,admitted).await?,0);
    for count in 1..=5 {
        let target=guardian(owner).await?.ok_or("guardian respawn")?;
        lethal(owner,admitted,target,5000+count).await?;
        assert_eq!(counter(owner,admitted).await?,i64::try_from(count)?);
        owner.refresh_quest_session(admitted.game_session_id,false).await;
        assert_eq!(guardian(owner).await?,None,"dead guardian is retired after settlement");
        owner.clock_origin=owner.clock_origin.checked_sub(std::time::Duration::from_secs(61)).ok_or("clock")?;
        owner.refresh_quest_session(admitted.game_session_id,false).await;
        if count==5 {assert_eq!(guardian(owner).await?,None,"quota completion cannot respawn another guardian");}
    }
    let extra=spawn(owner,GUARDIAN).await?;
    lethal(owner,admitted,extra,5010).await?;
    assert_eq!(counter(owner,admitted).await?,5,"bounded quota cannot over-credit");
    Ok(())
}

pub(super) async fn lethal_creature(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    target: ExactActorRef,
    command: u64,
    creature: &str,
) -> TestResult {
    lethal_creature_in_channel(owner, admitted, target, command, creature, DeathSettlement::Rewarded)
        .await
}

pub(super) async fn lethal_creature_with_quest_reactions(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    target: ExactActorRef,
    command: u64,
    creature: &str,
) -> TestResult {
    lethal_creature_in_channel(
        owner,
        admitted,
        target,
        command,
        creature,
        DeathSettlement::RewardedWithQuestReactions,
    )
    .await
}

pub(super) async fn lethal_creature_without_corpse(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    target: ExactActorRef,
    command: u64,
    creature: &str,
) -> TestResult {
    lethal_creature_in_channel(owner, admitted, target, command, creature, DeathSettlement::NoCorpse)
        .await
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DeathSettlement {
    Rewarded,
    RewardedWithQuestReactions,
    NoCorpse,
}

async fn lethal_creature_in_channel(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    target: ExactActorRef,
    command: u64,
    creature: &str,
    settlement: DeathSettlement,
) -> TestResult {
    assert_eq!(
        publish_creature_death_with_settlement(owner, admitted, target, command, creature, settlement).await?,
        settlement != DeathSettlement::NoCorpse,
        "native death settlement for {creature}",
    );
    Ok(())
}

pub(super) async fn publish_creature_death(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    target: ExactActorRef,
    command: u64,
    creature: &str,
) -> TestResult<bool> {
    publish_creature_death_with_settlement(owner, admitted, target, command, creature, DeathSettlement::Rewarded).await
}

async fn publish_creature_death_with_settlement(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    target: ExactActorRef,
    command: u64,
    creature: &str,
    settlement: DeathSettlement,
) -> TestResult<bool> {
    let actor = admitted.runtime_actor.ok_or("hunter")?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    assert!(
        owner
            .refresh_source_party_presence(actor, admitted.game_session_id)
            .await
    );
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native")?;
    let queue = owner.states.attack.lock().await.kills().clone();
    let observed = owner.owner_now();
    let now = observed.get() / 1000;
    {
        let mut runtime = owner.runtime.lock().await;
        let lease = runtime
            .bound_attacker_lease(actor, admitted.game_session_id)
            .map_err(debug)?;
        let health = i64::try_from(
            runtime
                .live_creature_health(target)
                .ok_or_else(|| format!("no live creature for {creature}"))?,
        )?;
        runtime
            .borrow_exact_actor_commit_at_us(observed.get())
            .commit_swing_damage_for_bound_attacker(
                target,
                actor,
                CommandRef::new(
                    admitted.game_session_id,
                    CommandId::new(command).map_err(debug)?,
                ),
                1,
                crate::foundation::OwnerDamageCommand {
                    target: creature.as_bytes(),
                    occurrence: admitted.game_session_id.as_bytes(),
                    binding: b"questpc7-native-objectives",
                    damage: health,
                },
            )
            .map_err(debug)?;
        let states = if settlement == DeathSettlement::RewardedWithQuestReactions || creature == "oteryn:creature.king_zelos" {
            Some(owner.states.spell_states.lock().await)
        } else {
            None
        };
        // Duplicate lethal notification must retain just one quest credit.
        for _ in 0..2 {
            crate::gameplay_transport::kill_reward::record_creature_kill(
                &mut runtime,
                KillSink {
                    prey: states.as_deref(),
                    activity: &[],
                    queue: &queue,
                    rewards: native.reward_table(),
                    charms: None,
                },
                target,
                crate::combat::CapturedRewardPrincipal {
                    character: lease.character_id(),
                    lease_generation: lease.generation(),
                    session: admitted.game_session_id,
                    actor,
                },
                now,
                Some(observed),
            );
        }
        if settlement == DeathSettlement::NoCorpse {
            assert!(!runtime.contains_live_creature(target));
            assert!(
                !runtime.visible_corpses().iter().any(|corpse| corpse.identity == target.corpse_identity())
            );
        }
    }
    let queued = queue.has_session(admitted.game_session_id);
    // The node asks again on its next turn when due steps of other creatures came first.
    const TURNS: usize = 8;
    let mut drained = DrainOutcome::Deferred;
    for _ in 0..TURNS {
        drained = owner.drain_kill_rewards(admitted.game_session_id).await;
        if drained != DrainOutcome::Deferred {
            break;
        }
        // Another owner may still be returning the holder; the node's next turn comes later too.
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(drained, DrainOutcome::Drained);
    Ok(queued)
}

pub(super) async fn reward(owner:&mut ComposedFreshAdmission<'_, '_, '_>,a:&mut AdmittedSession,h:&Harness)->TestResult {
 use crate::gameplay_transport::connection::FreshAdmissionAuthority;
 use oteryn_protocol_oteryn::world_object::{decode_use_result,UseDisposition};
 let mut selected=a.continuity.selected_capabilities.as_slice().to_vec(); selected.extend([3,4,6,11,15,18,25]);selected.sort_unstable();selected.dedup();
 let offered=crate::gameplay_transport::appearance_change::offer::offered(owner.offered_capabilities(),owner.appearance_available());
 a.continuity.selected_capabilities=crate::gameplay_transport::capabilities::SelectedCapabilities::select(&offered,&selected).ok_or("capabilities")?;
 // Four physical output entries need four free main-backpack slots.
 let occupied:i64=sqlx::query_scalar("SELECT count(*) FROM game_item_container_entries e JOIN game_item_container_slots s ON s.character_id=e.character_id AND s.item_instance_id=e.parent_item_instance_id WHERE s.character_id=encode($1,'hex')::uuid").bind(super::fixture::id(41).as_slice()).fetch_one(&h.pool).await?;
 for ordinal in occupied..17 {
  let f=owner.current_quest_fence(a.game_session_id).await.map_err(|()|"fence")?.ok_or("fence")?;
  super::quest_world_callbacks_fixtures::input_item(owner,f.item_fence(),&oteryn_gameplay_quests::quest::world_callbacks::Offering {position:Position{x:33079,y:32015,floor:-13},item:format!("oteryn:item.tibia.i{}",if ordinal==16 {3578} else {2854}),count:1},9000+u64::try_from(ordinal)?,true).await?;
 }
 let filled:i64=sqlx::query_scalar("SELECT count(*) FROM game_item_container_entries e JOIN game_item_container_slots s ON s.character_id=e.character_id AND s.item_instance_id=e.parent_item_instance_id WHERE s.character_id=encode($1,'hex')::uuid").bind(super::fixture::id(41).as_slice()).fetch_one(&h.pool).await?;assert_eq!(filled,17,"fixture must occupy17 distinct physical slots");
 let payload=super::questpc7_hoist_story_fixtures::target(owner,Position{x:33080,y:32014,floor:-13},2469)?;
 tokio::time::sleep(std::time::Duration::from_millis(210)).await;
 let rejected_n=a.continuity.next_command_id;
 let rejected=super::quest_world_callbacks_fixtures::wire(owner,a,rejected_n,2,payload.clone()).await?;
 assert_eq!(decode_use_result(&rejected).map_err(debug)?,UseDisposition::Rejected,"all four outputs must fit");
 let f=owner.current_quest_fence(a.game_session_id).await.map_err(|()|"fence")?.ok_or("fence")?;
 let state=owner.root.read_character_quest_state(owner.character,f.character_id).await.map_err(debug)?;
 assert_eq!(state.tracks().get("oteryn:quest-progress/questpc7/hidden/programme"),Some(&1),"capacity refusal rolls back progress");
 let sources:i64=sqlx::query_scalar("SELECT count(*) FROM game_quest_reward_sources WHERE transition_key='oteryn:quest-callback/questpc7-hidden-valuables'").fetch_one(&h.pool).await?;assert_eq!(sources,0,"no partial reward source");
 for item in [3040,3030,3032,3033] {assert_eq!(super::questpc7_outfit_items_fixtures::quantity(h,item).await?,0,"capacity refusal creates no partial output");}
 super::questpc7_outfit_items_fixtures::use_token(owner,a,3578).await?;

 tokio::time::sleep(std::time::Duration::from_millis(210)).await;
 let n=a.continuity.next_command_id;
 let reply=super::quest_world_callbacks_fixtures::wire(owner,a,n,2,payload.clone()).await?;
 assert_eq!(decode_use_result(&reply).map_err(debug)?,UseDisposition::Committed);
 for (item,expected) in [(3040,2),(3030,1),(3032,1),(3033,1)] {
  let count:Option<i64>=sqlx::query_scalar("SELECT sum(i.quantity)::bigint FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) JOIN game_item_container_slots s ON s.character_id=e.character_id AND s.item_instance_id=e.parent_item_instance_id WHERE s.character_id=encode($1,'hex')::uuid AND i.lifecycle=1 AND i.definition_production_key=$2").bind(super::fixture::id(41).as_slice()).bind(format!("oteryn:item.tibia.i{item}")).fetch_one(&h.pool).await?;
  assert_eq!(count.unwrap_or(0),expected,"all valuables belong directly in the main backpack: {item}");
 }
 assert_eq!(super::quest_world_callbacks_fixtures::wire(owner,a,n,2,payload).await?,reply,"exact USE replay");
 let completed:bool=sqlx::query_scalar("SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key='oteryn:quest.hidden_threats_quest'").bind(super::fixture::id(41).as_slice()).fetch_one(&h.pool).await?; assert!(completed);
 Ok(())
}

async fn lethal(owner:&ComposedFreshAdmission<'_, '_, '_>, admitted:&AdmittedSession,target:ExactActorRef,command:u64)->TestResult {
    lethal_creature(owner,admitted,target,command,CREATURE).await
}
