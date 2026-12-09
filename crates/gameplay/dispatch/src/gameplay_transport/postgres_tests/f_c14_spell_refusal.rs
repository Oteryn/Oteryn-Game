use super::cyclopedia_fixtures::support::exchange;
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::tutorial_vitals_fixture::{admit, native_asset_revisions, publish_native_activation};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::spell::{Carrier, ManaCost, SpellBook, Vocation};
use oteryn_protocol_oteryn::{CommandStatus, actor_spell as wire};
use std::collections::BTreeSet;
use std::num::NonZeroU32;

#[test]
fn automatic_learning_preserves_manual_unlocks_and_cast_refuses_ineligible_spells() -> TestResult {
    run_async(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "f_c14_spell_refusal", false, false).await?;
        let request = prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = production_generation_with_pin(world, "content-1")?;
        let active = controller.active().ok_or("active generation")?;
        let formula = active
            .native_gameplay()
            .and_then(|native| native.training_formula())
            .ok_or("training formula")?;
        let room = pin.qualified_room();
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (2, 0, 7),
        );
        let mut deps = Dependencies::with_content(
            channel_pin,
            room.clone(),
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        deps.combat_room = Some(room.clone());
        publish_native_activation(&h, &pin).await?;
        native_asset_revisions(&h, active).await?;
        sqlx::query(
            "INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)",
        )
        .bind(id(41).as_slice())
        .execute(&h.pool)
        .await?;

        // Paid and quest spells are both represented by learning_required in the cast book.
        let cases = [
            ("automatic", Vocation::Druid, 1, false, None),
            (
                "higher_level",
                Vocation::Druid,
                2,
                false,
                Some(wire::SpellCastDisposition::LevelTooLow),
            ),
            (
                "paid",
                Vocation::Druid,
                1,
                true,
                Some(wire::SpellCastDisposition::NotAvailable),
            ),
            (
                "quest",
                Vocation::Druid,
                1,
                true,
                Some(wire::SpellCastDisposition::NotAvailable),
            ),
            (
                "wrong_vocation",
                Vocation::Knight,
                1,
                false,
                Some(wire::SpellCastDisposition::NotAvailable),
            ),
        ];
        let template = deps.spells.spoken("exura").ok_or("Light Healing")?.spell;
        let key = |name: &str| format!("candidate:spell/c14_{name}");
        deps.spells = SpellBook::new(
            cases
                .iter()
                .map(|(name, vocation, level, learning_required, _)| {
                    let mut spell = template.clone();
                    spell.key = key(name);
                    spell.carrier = Carrier::Instant {
                        words: format!("c14 {name}"),
                        takes_parameter: false,
                    };
                    spell.vocations = [*vocation].into();
                    spell.level = *level;
                    spell.learning_required = *learning_required;
                    spell.mana = ManaCost::Fixed(0);
                    spell
                })
                .collect(),
        )
        .map_err(debug)?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        let mut admitted = deps.admitted;
        let session = admitted.game_session_id;
        Box::pin(owner.admit_progression_session(&mut admitted)).await;
        let seed = DurableBuildState::default();
        h.root
            .commit_character_build(
                &authority,
                &h.node,
                current_fence(&owner, session).await?,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                    cause: BuildCause::VocationChoice,
                    after: convert_vocation(formula, &seed, "druid").map_err(debug)?,
                    before: seed,
                    pruned_stance: None,
                },
                formula,
            )
            .await
            .map_err(debug)?;
        admit(&owner, &deps, &request).await?;

        let fence = current_fence(&owner, session).await?;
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
        let grants = BTreeSet::from([key("automatic")]);
        assert_eq!(
            h.root
                .read_character_known_spells(&authority, fence.character_id)
                .await
                .map_err(debug)?,
            grants
        );
        admitted.item_fence = Some(fence.item_fence());
        admitted.first_entry = FirstEntryOutcome::Positioned;

        let mut command = 0;
        for (name, _, _, _, expected) in cases {
            let Some(expected) = expected else {
                continue;
            };
            command += 1;
            let index = deps
                .spells
                .spells
                .iter()
                .position(|spell| spell.key == key(name))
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
            assert_eq!(status, CommandStatus::Accepted, "{name}");
            assert_eq!(
                wire::decode_spell_cast_result(&reply).map_err(debug)?,
                expected,
                "{name}"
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
