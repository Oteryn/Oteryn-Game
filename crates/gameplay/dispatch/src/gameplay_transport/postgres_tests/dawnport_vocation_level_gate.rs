//! Oressa refuses a first-vocation confirmation below level 8 through the real dispatch. The
//! refusal releases the confirmation: the conversation continues normally and no later line,
//! after the Character reaches level 8, commits the refused choice without a new `yes`.
use super::fixture::{Harness, debug, id, run};
use super::tutorial_vitals_fixture::admit;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::NO_VOCATION;
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::foundation::{
    ExactActorRef, GameSessionId, MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use crate::gameplay_transport::vocation_choice::DAWNPORT_CHOICE_NPC;
use crate::spell::Vocation;
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_simulation_determinism::{ExactI64, SemanticTimeMicros};
use std::sync::Arc;
use std::time::{Duration, Instant};

const CHOICE_LEVEL: u32 = 8;
const REFUSAL: &str = "Reach level 8 before making your first vocation choice.";

#[test]
fn dawnport_vocation_level_gate_postgres_refusal_below_level_8_releases_the_confirmation()
-> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("dawnport-vocation-level-gate", || {
        scenario("dawnport_vocation_level_gate")
    })
}

async fn award(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
    session: GameSessionId,
    occurrence: u8,
    amount: i64,
) -> TestResult<u32> {
    let progression = owner
        .progression_binding(session)
        .ok_or("progression binding")?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "fence read")?
        .ok_or("fence")?;
    h.root
        .commit_character_experience(
            authority,
            &h.node,
            fence,
            ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(occurrence))
                    .map_err(debug)?,
                amount: ExactI64::new(amount),
                context: progression.context.clone(),
                policy_revision: progression.policy_revision.clone(),
                reward_revision: progression.reward_revision.clone(),
                policy: progression.policy.clone(),
            },
        )
        .await
        .map_err(debug)?;
    Ok(h.root
        .read_character_progression(authority, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("progress")?
        .level)
}

async fn talk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    npc: EntityRef,
    command_id: u64,
    text: &str,
) -> TestResult<(NpcIntentDisposition, Vec<String>)> {
    owner.clock_origin = Instant::now()
        .checked_sub(Duration::from_secs(command_id))
        .ok_or("clock")?;
    let outcome = Box::pin(owner.npc_talk(
        actor,
        UseCommand {
            game_session_id: session,
            command_id,
            item_fence: None,
        },
        NpcTalkIntent {
            npc_actor: npc,
            text: text.into(),
        },
    ))
    .await;
    Ok((
        outcome.disposition,
        outcome
            .conversation
            .map(|conversation| conversation.lines)
            .unwrap_or_default(),
    ))
}

fn scenario(tag: &str) -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, tag, false, false).await?;
        let request = prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let dependencies = Dependencies::new()?;
        let (actor, session) = (dependencies.actor, dependencies.admitted.game_session_id);
        let (controller, _) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                dependencies.admitted.world_id,
                "content-1",
            )?;
        let active = controller.active().ok_or("active generation")?;
        let mut owner = dependencies.owner(&h, &authority);
        owner.active_generation = Some(active);
        let mut admitted = dependencies.admitted;
        Box::pin(owner.admit_progression_session(&mut admitted)).await;
        let progression = owner
            .progression_binding(session)
            .ok_or("progression binding")?;
        let choice_minimum = progression
            .policy
            .thresholds
            .iter()
            .find(|threshold| threshold.level == CHOICE_LEVEL)
            .ok_or("level 8 threshold")?
            .minimum_experience
            .get();
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|()| "fence read")?
            .ok_or("fence")?;
        let start = h
            .root
            .read_character_progression(&authority, fence.character_id)
            .await
            .map_err(debug)?
            .ok_or("progress")?
            .total_experience
            .get();
        // One experience point below the level 8 threshold: the last refused level.
        let below = award(
            &h,
            &owner,
            &authority,
            session,
            91,
            choice_minimum - 1 - start,
        )
        .await?;
        assert_eq!(below, CHOICE_LEVEL - 1);
        owner.active_generation = None;
        admit(&owner, &dependencies, &request).await?;
        owner.active_generation = Some(active);
        let npc = {
            let mut runtime = dependencies.runtime.lock().await;
            let at = runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .position();
            runtime
                .place_npcs(
                    &NpcPlacementTable {
                        npcs: vec![NpcPlacements {
                            key: DAWNPORT_CHOICE_NPC.into(),
                            placements: vec![NpcPlacement {
                                x: u16::try_from(at.x + 1)?,
                                y: u16::try_from(at.y)?,
                                floor: -i8::try_from(at.floor)?,
                                direction: MovementFacing::South,
                            }],
                        }],
                    },
                    |_| true,
                    true,
                )
                .map_err(debug)?;
            let placed = runtime.visible_entities().npcs[0];
            EntityRef {
                identity: placed.actor.placement_identity(),
                generation: placed.generation,
            }
        };
        owner.states.chat.admit(
            session,
            "Dawnport candidate",
            SemanticTimeMicros::from_micros(0),
        );
        owner.states.chat.set_npc_service(session);
        owner
            .states
            .chat
            .install_npc_talk(Arc::new(NpcTalkBook::default()));
        let ok = NpcIntentDisposition::Ok;
        let refused = NpcIntentDisposition::Rejected;
        let lines = |line: &str| vec![line.to_owned()];
        let script = [
            (
                "hi",
                ok,
                lines("Welcome. Ask about a vocation when you are ready to choose."),
            ),
            (
                "knight",
                ok,
                lines("Do you wish to become a knight? Say yes to confirm, or no to reconsider."),
            ),
            ("yes", refused, lines(REFUSAL)),
            (
                "no",
                ok,
                lines("Take your time before choosing your vocation."),
            ),
            (
                "sorcerer",
                ok,
                lines(
                    "Do you wish to become a sorcerer? Say yes to confirm, or no to reconsider.",
                ),
            ),
            ("yes", refused, lines(REFUSAL)),
        ];
        for (command_id, (text, disposition, expected)) in (1..).zip(script) {
            assert_eq!(
                talk(&mut owner, actor, session, npc, command_id, text).await?,
                (disposition, expected),
                "{text}"
            );
        }
        assert!(
            owner
                .states
                .npc_conversations
                .dawnport_choice(session)
                .is_none(),
            "a refused confirmation is released"
        );
        let reached = award(&h, &owner, &authority, session, 95, 1).await?;
        assert_eq!(reached, CHOICE_LEVEL);
        assert_eq!(
            talk(&mut owner, actor, session, npc, 7, "bye").await?,
            (ok, lines("Farewell."))
        );
        let build = h
            .root
            .read_character_build_state(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        assert_eq!(build.vocation(), NO_VOCATION);
        let receipts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_build_receipts WHERE cause='vocation_choice'",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(receipts, 0);
        {
            let runtime = dependencies.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            assert_eq!(
                states
                    .get(&runtime, actor, session)
                    .ok_or("live vitals")?
                    .character_facts()
                    .vocation,
                Vocation::None
            );
        }
        eprintln!("DAWNPORT_VOCATION_LEVEL_GATE_POSTGRES_CASE_COMPLETED");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
