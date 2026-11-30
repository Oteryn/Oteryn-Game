use super::fixture::{Harness, debug};
use super::quest_world_callbacks_fixtures::{input_item, local, wire};
use super::{Dependencies, TestResult};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_gameplay_domain::domain::condition::ConditionValues;
use oteryn_gameplay_foundation::foundation::condition::{ApplicationFacts, ConditionDefinition};
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Offering};
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

pub(super) const NAME: &str = "assassin-erayo-house";

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    deps: &Dependencies,
    fence: CurrentCharacterGameplayFence,
    gate: &Callback,
    variant: &str,
) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::{
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
        encode_step_intent,
    };
    let entrance = gate
        .selector
        .native
        .as_ref()
        .ok_or("Erayo stair selector")?
        .position;
    let session = admitted.game_session_id;
    let actor = deps.actor;
    let ring = gate
        .step_any()
        .and_then(|rule| rule.carried_items.first())
        .ok_or("carried ring")?;
    if variant == "ring" {
        input_item(
            owner,
            fence.item_fence(),
            &Offering {
                position: entrance,
                item: ring.clone(),
                count: 1,
            },
            71,
            true,
        )
        .await?;
    }
    if matches!(variant, "invisible" | "expired") {
        let definition = ConditionDefinition::new(
            "fixture:erayo.invisibility",
            1,
            ConditionValues::Invisible {
                duration_ms: 60_000,
            },
        )
        .ok_or("invisibility definition")?;
        let mut runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let now = owner.owner_now().get();
        let stamp = runtime.issue_owner_work().map_err(debug)?;
        let base_speed = u16::try_from(
            states
                .get(&runtime, actor, session)
                .ok_or("Erayo player condition state")?
                .owned_base_speed(),
        )?;
        assert!(states.install_owned_player_self_use_test_condition(
            &runtime,
            runtime.owner_fence().map_err(debug)?,
            stamp,
            actor,
            session,
            &definition,
            &ApplicationFacts {
                now,
                base_speed,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: true,
                decision_root: &GameplayDecisionRoot::from_bytes(
                    runtime.content_pin().server_artifact_digest()
                ),
                occurrence: DecisionOccurrenceId::from_bytes(actor.placement_identity()),
            },
        ));
    }
    if variant == "expired" {
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(61))
            .ok_or("Erayo condition expiry clock")?;
    }
    let expected = if matches!(variant, "ring" | "invisible") {
        gate.teleport.ok_or("Erayo stair landing")?
    } else {
        gate.failure_teleport.ok_or("Erayo refusal destination")?
    };
    let read_quest = || {
        owner
            .root
            .read_character_quest_state(owner.character, fence.character_id)
    };
    let before = read_quest().await.map_err(debug)?;
    let version: String = sqlx::query_scalar("SHOW server_version")
        .fetch_one(&h.pool)
        .await?;
    eprintln!("POSTGRES_CASE_STARTED Erayo variant={variant} server_version={version}");
    let reply = wire(
        owner,
        admitted,
        1,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        encode_step_intent(StepDirection::West),
    )
    .await?;
    assert_eq!(
        decode_step_result(&reply).map_err(debug)?,
        StepDisposition::Moved
    );
    let position = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?;
    assert_eq!(position.position(), local(expected));
    assert_eq!(read_quest().await.map_err(debug)?, before);
    if variant == "ring" {
        let current = owner
            .root
            .read_item_use_inventory(owner.character, owner.holder, fence.item_fence())
            .await
            .map_err(debug)?;
        assert!(
            current
                .backpack
                .iter()
                .flat_map(|bag| &bag.entries)
                .any(|entry| {
                    entry.item.definition.production_key == *ring && entry.item.quantity == 1
                }),
            "the carried ring survives entry"
        );
    }
    Ok(())
}
