use super::cyclopedia_fixtures::support::exchange;
use super::death_ml_loss_composed_fixtures::{current_fence, production_input_with_source};
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::tutorial_vitals_fixture::{native_asset_revisions, publish_native_activation};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::native_gameplay::PinnedGameplayBytes;
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::foundation::{ChannelContentPin, CharacterLease, WorldId};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::spell_character_facts::{CastFactsLoad, load_character_cast_facts};
use crate::spell::Vocation;
use oteryn_protocol_oteryn::{CommandStatus, actor_spell as wire};
use sha2::{Digest, Sha256};
use std::num::NonZeroU32;

#[test]
fn automatic_learning_preserves_manual_unlocks_and_cast_refuses_ineligible_spells() -> TestResult {
    run_async(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "f_c14_spell_refusal", false, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let mut input = production_input_with_source(
            "content-1",
            Some(include_bytes!(
                "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
            )),
        )?;
        let mut catalog: serde_json::Value = serde_json::from_slice(&input.catalog.bytes)?;
        let definitions = catalog["bundles"].as_array_mut().ok_or("spell bundles")?;
        // The catalog represents both purchased and quest-granted spells with learning_required.
        // Keep both spells' real identities and execution profiles in the activated fixture.
        let paid = "candidate:spell/intense_healing";
        let quest = "candidate:spell/ultimate_healing";
        let wrong_vocation = "candidate:spell/divine_healing";
        for (key, learning_required) in [(paid, true), (quest, true), (wrong_vocation, false)] {
            let spell = definitions
                .iter_mut()
                .map(|row| &mut row["bundle"]["spell"])
                .find(|spell| spell["identity"]["key"] == key)
                .ok_or("manual-unlock spell definition")?;
            spell["requirements"]["level"] = 1.into();
            spell["requirements"]["learning_required"] = learning_required.into();
            spell["costs"]["mana"] = 0.into();
        }
        input.catalog = pin_json(&catalog)?;
        let mut selection: serde_json::Value =
            serde_json::from_slice(&input.source_selection.bytes)?;
        selection["catalog_sha256"] = input.catalog.sha256.clone().into();
        input.source_selection = pin_json(&selection)?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::try_activate_input(world, &input)
                .map_err(debug)?;
        let active = controller.active().ok_or("active generation")?;
        let native = active.native_gameplay().ok_or("native content")?;
        let formula = native.training_formula().ok_or("training formula")?;
        let room = pin.qualified_room();
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (2, 11, -7),
        );
        let mut deps =
            Dependencies::with_content(channel_pin, room.clone(), native.spell_book().clone())?;
        deps.combat_room = Some(room.clone());
        publish_native_activation(&h, &pin).await?;
        native_asset_revisions(&h, active).await?;
        sqlx::query(
            "INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)",
        )
        .bind(id(41).as_slice())
        .execute(&h.pool)
        .await?;

        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        let mut admitted = deps.admitted;
        let session = admitted.game_session_id;
        Box::pin(owner.admit_progression_session(&mut admitted)).await;
        let seed = DurableBuildState::default();
        let build = convert_vocation(formula, &seed, "druid").map_err(debug)?;
        h.root
            .commit_character_build(
                &authority,
                &h.node,
                current_fence(&owner, session).await?,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                    cause: BuildCause::VocationChoice,
                    after: build.clone(),
                    before: seed,
                    pruned_stance: None,
                },
                formula,
            )
            .await
            .map_err(debug)?;
        h.root
            .initialize_familiar_group(&authority, &h.node, current_fence(&owner, session).await?)
            .await
            .map_err(debug)?;

        let fence = current_fence(&owner, session).await?;
        let CastFactsLoad::Ready { facts, .. } =
            load_character_cast_facts(&h.root, &authority, fence.character_id).await
        else {
            return Err("durable Druid cast facts".into());
        };
        assert_eq!((facts.level, facts.vocation), (1, Vocation::Druid));
        {
            let actor = deps.actor;
            let mut runtime = owner.runtime.lock().await;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    actor,
                    session,
                    CharacterLease::new(
                        crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                            .map_err(debug)?,
                        fence.character_lease_generation,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            let mut states = owner.states.spell_states.lock().await;
            states
                .initialize(&runtime, actor, session, facts, (0, 0), owner.owner_now())
                .ok_or("live Druid cast facts")?;
            assert!(states.load_owned_build(&runtime, actor, session, &build));
            states
                .get_mut(&runtime, actor, session)
                .ok_or("caster")?
                .enable_owned_training(&build, formula)
                .map_err(debug)?;
        }
        let initial = h
            .root
            .read_character_progression(&authority, fence.character_id)
            .await
            .map_err(debug)?
            .ok_or("initial progression")?;
        assert!(
            owner
                .reconcile_automatic_spells(
                    fence.character_id,
                    session,
                    fence.expected_character_revision,
                    1,
                    Vocation::Druid
                )
                .await
        );
        let grants = h
            .root
            .read_character_known_spells(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        assert!(grants.contains("candidate:spell/magic_patch"), "{grants:?}");
        let cases = [
            (
                "candidate:spell/light_healing",
                wire::SpellCastDisposition::LevelTooLow,
            ),
            (paid, wire::SpellCastDisposition::NotAvailable),
            (quest, wire::SpellCastDisposition::NotAvailable),
            (wrong_vocation, wire::SpellCastDisposition::NotAvailable),
        ];
        for (key, _) in cases {
            assert!(!grants.contains(key), "automatically learned {key}");
        }
        admitted.item_fence = Some(fence.item_fence());
        admitted.first_entry = FirstEntryOutcome::Positioned;

        for (sequence, (key, expected)) in cases.into_iter().enumerate() {
            let command = u64::try_from(sequence + 1)?;
            let index = deps
                .spells
                .spells
                .iter()
                .position(|spell| spell.key == key)
                .ok_or("spell definition")?;
            let spell = NonZeroU32::new(u32::try_from(index + 1)?).ok_or("cast index")?;
            let intent = wire::encode_spell_cast_intent(&wire::SpellCastIntent {
                spell,
                target: wire::SpellTarget::None,
                aim_at_target: false,
            });
            let (status, reply) = exchange(
                &owner,
                &mut admitted,
                command,
                wire::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                &intent,
            )
            .await?;
            assert_eq!(status, CommandStatus::Accepted, "{key}");
            assert_eq!(
                wire::decode_spell_cast_result(&reply).map_err(debug)?,
                expected,
                "{key}"
            );
            assert_eq!(
                h.root
                    .read_character_known_spells(&authority, fence.character_id)
                    .await
                    .map_err(debug)?,
                grants
            );
            assert_eq!(
                h.root
                    .read_character_progression(&authority, fence.character_id)
                    .await
                    .map_err(debug)?,
                Some(initial.clone())
            );
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED automatic_learning_preserves_manual_unlocks_and_cast_refuses_ineligible_spells"
        );
        Ok(())
    })
}

fn pin_json(value: &serde_json::Value) -> TestResult<PinnedGameplayBytes> {
    let bytes = serde_json::to_vec(value)?;
    let sha256 = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(PinnedGameplayBytes { bytes, sha256 })
}
