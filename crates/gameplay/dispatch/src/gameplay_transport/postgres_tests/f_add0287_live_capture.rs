use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::fixture::{Harness, debug, id, run};
use super::item_look_fixtures::read_frame;
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::tutorial_vitals_fixture::{admit, publish_native_activation};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::foundation::{ChannelContentPin, MovementLocalPosition, WorldId};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    ConnectionEnd, FirstEntryOutcome, IDLE_LIVENESS, serve_admitted,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::{
    self as wire, CommandStatus, MessageType, actor_spell, actor_spell_catalog as catalog, attack,
    presentation, world_spatial_entities::EntityRef,
};
use oteryn_simulation_determinism::ExactI64;
use std::{num::NonZeroU32, time::Duration};
use tokio::io::DuplexStream;

const RAT: &str = "oteryn:creature.rat";
const LIGHT_HEALING: &str = "candidate:spell/light_healing";

#[test]
fn attack_earned_level_grants_light_healing_and_serves_its_catalog_and_cooldown() -> TestResult {
    scenario_thread::run("f_add0287_live_capture", || {
        run(async |admin| {
            let (controller, pin) = production_generation_with_source(
                WorldId::decode(&id(42)).map_err(debug)?,
                "content-1",
                Some(include_bytes!(
                    "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
                )),
            )?;
            let active = controller.active().ok_or("activated generation")?;
            let native = active.native_gameplay().ok_or("native gameplay")?;
            let formula = native.training_formula().ok_or("vocation formula")?;
            let room = pin.qualified_room().clone();
            // The authored entry tile is protected. Use the open Thalom tiles next to it,
            // as in the kill-reward fixture.
            let channel_pin = ChannelContentPin::from_activation(
                WorldId::decode(&id(42)).map_err(debug)?,
                pin.activation_sequence(),
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                room.frame_binding().digest(),
                room.map_revision_digest(),
                (2, 11, -7),
            );
            let mut deps = Dependencies::with_content(
                channel_pin.clone(),
                room.clone(),
                native.spell_book().clone(),
            )?;
            deps.combat_room = Some(room);
            let h =
                Harness::create_with_admission_seed(admin, "f_add0287_live", false, false).await?;
            let request = prepare_current_session(&h).await?;
            publish_native_activation(&h, &pin).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(active);
            let mut admitted = deps.admitted;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[
                    wire::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
                    7, // Actor vitals and spell cast intent.
                    attack::CAPABILITY_ATTACK_V1,
                    presentation::CAPABILITY_PRESENTATION_V1,
                    catalog::CAPABILITY_ACTOR_SPELL_CATALOG_V1,
                ],
            )
            .ok_or("spell catalog, presentation and attack selection")?;
            let session = admitted.game_session_id;
            Box::pin(owner.admit_progression_session(&mut admitted)).await;
            let progression = owner.progression_binding(session).ok_or("progression")?;
            let fence = current_fence(&owner, session).await?;
            let druid =
                convert_vocation(formula, &DurableBuildState::default(), "druid").map_err(debug)?;
            h.root
                .commit_character_build(
                    &authority,
                    &h.node,
                    fence,
                    BuildChangeRequest {
                        occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                        cause: BuildCause::VocationChoice,
                        before: DurableBuildState::default(),
                        after: druid.clone(),
                        pruned_stance: None,
                    },
                    formula,
                )
                .await
                .map_err(debug)?;
            let threshold = progression
                .policy
                .thresholds
                .iter()
                .find(|row| row.level == 8)
                .ok_or("level 8 threshold")?
                .minimum_experience
                .get();
            // Begin one XP below level 8. Only the real kill can cross the threshold.
            let fence = current_fence(&owner, session).await?;
            h.root
                .commit_character_experience(
                    &authority,
                    &h.node,
                    fence,
                    ExperienceAwardRequest {
                        occurrence: ExperienceRewardOccurrence::from_bytes(id(91))
                            .map_err(debug)?,
                        amount: ExactI64::new(threshold - 1),
                        context: progression.context.clone(),
                        policy_revision: progression.policy_revision.clone(),
                        reward_revision: progression.reward_revision.clone(),
                        policy: progression.policy.clone(),
                    },
                )
                .await
                .map_err(debug)?;
            // Use the shared vitals fixture's fallback equipment admission, then activate
            // the native equipment reader for the actual combat connection.
            owner.active_generation = None;
            admit(&owner, &deps, &request).await?;
            owner.active_generation = Some(active);
            sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING")
                .bind(id(41).as_slice()).execute(&h.pool).await?;
            let fence = current_fence(&owner, session).await?;
            admitted.item_fence = Some(fence.item_fence());
            let before = h
                .root
                .read_character_progression(&authority, fence.character_id)
                .await
                .map_err(debug)?
                .ok_or("level before attack")?;
            assert_eq!(
                (before.level, before.total_experience.get()),
                (7, threshold - 1)
            );
            assert!(
                !h.root
                    .read_character_known_spells(&authority, fence.character_id)
                    .await
                    .map_err(debug)?
                    .contains(LIGHT_HEALING)
            );
            let target = {
                let mut runtime = deps.runtime.lock().await;
                {
                    let mut states = owner.states.spell_states.lock().await;
                    assert!(states.load_owned_build(&runtime, deps.actor, session, &druid));
                    states
                        .get_mut(&runtime, deps.actor, session)
                        .ok_or("caster")?
                        .enable_owned_training(&druid, formula)
                        .map_err(debug)?;
                }
                native
                    .install_companion_policies(&mut runtime)
                    .map_err(debug)?;
                runtime
                    .realize_native_qualification_spawn(
                        channel_pin,
                        RAT,
                        MovementLocalPosition {
                            x: 1,
                            y: 11,
                            floor: -7,
                        },
                    )
                    .map_err(debug)?;
                let rat = runtime
                    .visible_entities()
                    .creatures
                    .first()
                    .copied()
                    .ok_or("Rat")?;
                runtime
                    .set_test_creature_health(rat.actor, 1)
                    .map_err(debug)?;
                EntityRef {
                    identity: rat.actor.placement_identity(),
                    generation: rat.generation,
                }
            };

            let (mut server, client) = tokio::io::duplex(1 << 20);
            let (ended, result) = tokio::time::timeout(Duration::from_secs(45), async {
                tokio::join!(
                    serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS),
                    exercise(client, target),
                )
            })
            .await?;
            result?;
            assert!(
                matches!(ended, ConnectionEnd::AdmittedThenDisconnected(_)),
                "{ended:?}"
            );
            let after = h
                .root
                .read_character_progression(&authority, fence.character_id)
                .await
                .map_err(debug)?
                .ok_or("level after attack")?;
            assert_eq!(after.level, 8);
            assert!(after.total_experience.get() >= threshold);
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_xp_receipts")
                .fetch_one(&h.pool)
                .await?;
            assert_eq!(count, 2, "the seed and exactly one kill award");
            assert!(
                h.root
                    .read_character_known_spells(&authority, fence.character_id)
                    .await
                    .map_err(debug)?
                    .contains(LIGHT_HEALING)
            );
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            eprintln!(
                "POSTGRES_CASE_COMPLETED attack_earned_level_grants_light_healing_and_serves_its_catalog_and_cooldown"
            );
            Ok(())
        })
    })
}

async fn exercise(mut client: DuplexStream, target: EntityRef) -> TestResult {
    let before = read_catalog_snapshot(&mut client).await?;
    let (slot, learned, available) = light_healing(&before)?;
    assert_eq!((learned, available), (false, false));
    let payload = attack::encode_attack_target_intent(Some(&target)).map_err(debug)?;
    send(
        &mut client,
        1,
        attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
        &payload,
    )
    .await?;
    let mut accepted = false;
    let grant = loop {
        let bytes = read_frame(&mut client).await?;
        let frame = wire::decode_wire_envelope(&bytes).map_err(debug)?;
        if frame.message_type() == MessageType::CommandResult {
            let result = wire::decode_command_result(frame.payload()).map_err(debug)?;
            assert_eq!(
                (result.command_id, result.status),
                (1, CommandStatus::Accepted)
            );
            assert_eq!(
                attack::decode_attack_intent_result(result.payload).map_err(debug)?,
                attack::AttackIntentDisposition::Ok
            );
            accepted = true;
        } else if frame.message_type() == MessageType::StateDelta {
            let delta = wire::decode_state_delta(frame.payload()).map_err(debug)?;
            if delta.domain_id == catalog::STATE_DOMAIN_ACTOR_SPELL_CATALOG {
                assert!(accepted, "the accepted attack precedes the replacement");
                assert_eq!((delta.base_revision, delta.new_revision), (1, 2));
                assert_eq!(light_healing(delta.payload)?, (slot, true, true));
                break bytes;
            }
        }
    };
    let cast = actor_spell::encode_spell_cast_intent(&actor_spell::SpellCastIntent {
        spell: NonZeroU32::new(slot).ok_or("Light Healing cast index")?,
        target: actor_spell::SpellTarget::None,
        aim_at_target: false,
    });
    send(
        &mut client,
        2,
        actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
        &cast,
    )
    .await?;
    let mut cast_accepted = false;
    let mut cooldown_frame = None;
    while !cast_accepted || cooldown_frame.is_none() {
        let bytes = read_frame(&mut client).await?;
        let frame = wire::decode_wire_envelope(&bytes).map_err(debug)?;
        if frame.message_type() == MessageType::CommandResult {
            let result = wire::decode_command_result(frame.payload()).map_err(debug)?;
            assert_eq!(
                (result.command_id, result.status),
                (2, CommandStatus::Accepted)
            );
            assert_eq!(
                actor_spell::decode_spell_cast_result(result.payload).map_err(debug)?,
                actor_spell::SpellCastDisposition::Cast
            );
            cast_accepted = true;
        } else if frame.message_type() == MessageType::StateDelta {
            let delta = wire::decode_state_delta(frame.payload()).map_err(debug)?;
            if delta.domain_id == presentation::STATE_DOMAIN_ACTOR_COOLDOWNS {
                let cooldowns =
                    presentation::decode_actor_cooldowns(delta.payload).map_err(debug)?;
                if cooldowns.entries.iter().any(|entry| {
                    entry.kind == presentation::ActorCooldownKind::Spell
                        && entry.id == slot
                        && entry.expires_at_ms > cooldowns.server_now_ms
                }) {
                    cooldown_frame = Some(bytes);
                }
            }
        }
    }
    if let Some(directory) = std::env::var_os("OTERYN_ADD0287_CAPTURE_DIR") {
        let directory = std::path::PathBuf::from(directory);
        std::fs::write(directory.join("catalog-before.bin"), before)?;
        std::fs::write(directory.join("catalog-grant.bin"), grant)?;
        std::fs::write(
            directory.join("catalog-cooldown.bin"),
            cooldown_frame.ok_or("spell cooldown frame")?,
        )?;
    }
    Ok(())
}

async fn read_catalog_snapshot(client: &mut DuplexStream) -> TestResult<Vec<u8>> {
    let mut payload = None;
    loop {
        let bytes = read_frame(client).await?;
        let frame = wire::decode_wire_envelope(&bytes).map_err(debug)?;
        match frame.message_type() {
            MessageType::SnapshotChunk => {
                let (_, domains) = wire::decode_snapshot_chunk(frame.payload()).map_err(debug)?;
                for domain in domains {
                    if domain.domain_id == catalog::STATE_DOMAIN_ACTOR_SPELL_CATALOG {
                        assert_eq!(domain.revision, 1);
                        assert!(payload.replace(domain.payload.to_vec()).is_none());
                    }
                }
            }
            MessageType::SnapshotCommit => {
                return payload.ok_or_else(|| "missing catalog snapshot".into());
            }
            _ => {}
        }
    }
}

fn light_healing(payload: &[u8]) -> TestResult<(u32, bool, bool)> {
    let catalog = catalog::decode_catalog(payload).map_err(debug)?;
    let spell = catalog
        .iter()
        .find(|spell| spell.words == "exura")
        .ok_or("Light Healing")?;
    Ok((spell.cast_index, spell.learned, spell.available))
}

async fn send(client: &mut DuplexStream, id: u64, command: u32, payload: &[u8]) -> TestResult {
    let frame = wire::encode_client_command(
        1,
        &wire::ClientCommandValue {
            command_id: id,
            command_type: command,
            payload,
        },
    )
    .map_err(debug)?;
    oteryn_session::write_frame(client, &frame)
        .await
        .map_err(debug)
}
