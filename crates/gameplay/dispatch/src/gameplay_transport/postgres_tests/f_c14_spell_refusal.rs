use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::tutorial_vitals_fixture::admit;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::spell::{Carrier, ManaCost, SpellBook, Vocation};
use oteryn_protocol_oteryn::actor_spell as wire;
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
        let mut deps = Dependencies::new()?;
        let (controller, _) = production_generation_with_pin(deps.admitted.world_id, "content-1")?;
        let active = controller.active().ok_or("active generation")?;
        let formula = active
            .native_gameplay()
            .and_then(|native| native.training_formula())
            .ok_or("training formula")?;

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
        // Use the existing fixture's entry without a native equipment catalogue.
        owner.active_generation = None;
        admit(&owner, &deps, &request).await?;

        let fence = current_fence(&owner, session).await?;
        let existing_manual_grant = key("earlier_quest_reward");
        sqlx::query(
            "INSERT INTO game_character_known_spells(character_id, spell_key) \
             VALUES (encode($1, 'hex')::uuid, $2)",
        )
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(&existing_manual_grant)
        .execute(&h.pool)
        .await?;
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
        let grants = BTreeSet::from([key("automatic"), existing_manual_grant]);
        assert_eq!(
            h.root
                .read_character_known_spells(&authority, fence.character_id)
                .await
                .map_err(debug)?,
            grants
        );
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
            let intent = wire::SpellCastIntent {
                spell,
                target: wire::SpellTarget::None,
                aim_at_target: false,
            };
            // These fixture definitions exercise the Channel cast gate. The
            // native wire owner requires an exact active-catalogue definition.
            let outcome = owner
                .cast_actor_spell(deps.actor, session, command, intent)
                .await;
            assert_eq!(outcome.disposition, expected, "{name}");
            assert_eq!(outcome.vitals, None, "{name}");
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
