use super::appearance_change_postgres_fixtures::observer_visibility_tests as observer;
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::pvp_live_fixtures::wait_for_login_protection_to_expire;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::bestiary_postgres_harness::{configured_admin, runtime};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    ChannelContentPin, CharacterLease, GameSessionId, MovementLocalPosition, RuntimeScopeRefV1,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority,
};
use crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities;
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of, native_cue_offer};
use oteryn_protocol_oteryn::presentation as wire;
use oteryn_protocol_oteryn::{actor_spell, attack, pvp_expert};
use std::num::NonZeroU32;

#[allow(
    dead_code,
    reason = "the wire and native client cases use different PostgreSQL shards"
)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Case {
    Refused,
    LostAck,
    CommitFailure,
    Client,
}

pub(super) fn scenario(
    case: Case,
    drive: impl AsyncFnOnce(
        &Harness,
        &ComposedFreshAdmission<'_, '_, '_>,
        AdmittedSession,
        NonZeroU32,
        Vec<u32>,
    ) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("cast-presentation", move || {
        let admin = configured_admin().ok_or("PostgreSQL admin route")?;
        let rt = runtime()?;
        let h = rt.block_on(Harness::create_with_admission_seed(
            admin,
            "add0023_cast",
            false,
            false,
        ))?;
        let exercise = async {
            let h = &h;
            let recovery = if matches!(case, Case::LostAck | Case::Client) {
                let source = RecoverySource::start(h).await?;
                prepare_owned_session(h).await?;
                Some(source)
            } else {
                prepare_current_session(h).await?;
                None
            };
            h.seed_pvp_target().await?;
            observer::admit(h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
            let source = include_bytes!(
                "../../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
            );

            let (controller, pin) =
                production_generation_with_source(world, "content-1", Some(source))?;
            let active = controller.active().ok_or("active generation")?;
            let native = active.native_gameplay().ok_or("native gameplay")?;
            let room = pin.qualified_room().clone();
            let floor = -7;
            let cp = ChannelContentPin::from_activation(
                world,
                1,
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                room.frame_binding().digest(),
                room.map_revision_digest(),
                (2, 11, floor),
            );
            let mut deps =
                Dependencies::with_content(cp, room.clone(), native.spell_book().clone())?;
            deps.combat_room = Some(room);
            let mut owner = deps.owner(h, &authority);
            owner.active_generation = Some(active);
            let _clock = owner.freeze_owner_clock_for_test();
            if let Some(recovery) = recovery.as_ref() {
                owner.evidence = &recovery.evidence;
            }
            let (declared, world_offer): (&[u32], &[_]) =
                if matches!(case, Case::LostAck | Case::Client) {
                    // The route fixture uses the item-view offer. Resume revalidates
                    // the original required set against that same offer.
                    (&[], owner.offered_capabilities())
                } else {
                    (
                        &[11, 30],
                        crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                    )
                };
            owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
                declared,
                RuntimeScopeRefV1::channel(world, deps.admitted.channel_id),
                1,
                "policy-1",
                world_offer,
            )
            .map_err(debug)?;
            let mut admitted = deps.admitted;
            let actor = deps.actor;
            let session = admitted.game_session_id;
            owner.admit_progression_session(&mut admitted).await;
            let progression = owner.progression_binding(session).ok_or("progression")?;
            let formula = native.training_formula().ok_or("formula")?;
            let druid =
                convert_vocation(formula, &DurableBuildState::default(), "druid").map_err(debug)?;
            h.root
                .commit_character_build(
                    &authority,
                    &h.node,
                    current_fence(&owner, session).await?,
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
            h.root
                .commit_character_experience(
                    &authority,
                    &h.node,
                    current_fence(&owner, session).await?,
                    ExperienceAwardRequest {
                        occurrence: ExperienceRewardOccurrence::from_bytes(id(91))
                            .map_err(debug)?,
                        amount: oteryn_simulation_determinism::ExactI64::new(98_800),
                        context: progression.context.clone(),
                        policy_revision: progression.policy_revision.clone(),
                        reward_revision: progression.reward_revision.clone(),
                        policy: progression.policy.clone(),
                    },
                )
                .await
                .map_err(debug)?;
            {
                let mut runtime = deps.runtime.lock().await;
                runtime
                    .initialize_first_entry_position(actor)
                    .map_err(debug)?;
                runtime
                    .bind_attacker_lease(
                        actor,
                        session,
                        CharacterLease::new(
                            crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                            2,
                        )
                        .map_err(debug)?,
                    )
                    .map_err(debug)?;
                let mut states = owner.states.spell_states.lock().await;
                assert!(
                    states
                        .initialize(
                            &runtime,
                            actor,
                            session,
                            crate::spell::cast::CharacterCastFacts {
                                level: 20,
                                ..crate::gameplay_transport::actor_spell::tests::FACTS
                            },
                            (0, 0),
                            owner.owner_now()
                        )
                        .is_some()
                );
                assert!(states.load_owned_build(&runtime, actor, session, &druid));
                states
                    .get_mut(&runtime, actor, session)
                    .ok_or("caster")?
                    .enable_owned_training(&druid, formula)
                    .map_err(debug)?;
            }
            let target = observer::initialize(&deps, &owner).await?;
            let target_session = GameSessionId::decode(&id(110)).map_err(debug)?;
            {
                let mut runtime = deps.runtime.lock().await;
                let before = runtime.read_actor_position(target).map_err(debug)?;
                runtime
                    .borrow_movement_position()
                    .commit_cardinal(before, MovementLocalPosition { x: 2, y: 12, floor })
                    .map_err(debug)?;
            }
            sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1),(encode($2,'hex')::uuid,1)").bind(id(41).as_slice()).bind(id(101).as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')").bind(id(42).as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',$2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'pvp-live-fixture')").bind(id(42).as_slice()).bind(2_i16).execute(&h.pool).await?;

            wait_for_login_protection_to_expire(&h.pool, session).await?;
            wait_for_login_protection_to_expire(&h.pool, target_session).await?;
            let offered = native_cue_offer::offered(
                if case == Case::Client {
                    // The cursor-cast fixture exercises the bundle-only aim mode.
                    crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES
                } else if case == Case::Refused {
                    world_offer
                } else {
                    owner.offered_capabilities()
                },
                true,
            );
            let mut requested = vec![4, 6, 7, wire::CAPABILITY_PRESENTATION_V1];
            if matches!(case, Case::LostAck | Case::Client) {
                requested.extend_from_slice(owner.required_capabilities.effective());
            }
            if matches!(case, Case::Refused | Case::Client) {
                requested.push(actor_spell::CAPABILITY_SPELL_AIM_MODE_V1);
            }
            requested.sort_unstable();
            requested.dedup();
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(&offered, &requested)
                    .ok_or("cast and presentation capabilities")?;
            assert_eq!(
                admitted.continuity.selected_capabilities.as_slice(),
                requested
            );
            admitted.first_entry = FirstEntryOutcome::Positioned;
            admitted.item_fence = if case == Case::Client {
                Some(current_fence(&owner, session).await?.item_fence())
            } else {
                item_fence_of(
                    FreshAdmissionStore::from_root(h.root.clone())
                        .current_session(session)
                        .await?,
                )
            };
            assert_eq!(
                owner
                    .expert_fight_modes(
                        actor,
                        session,
                        1,
                        pvp_expert::ExpertFightModes {
                            modes: attack::FightModes {
                                secure: false,
                                ..attack::FightModes::DEFAULT
                            },
                            expert: pvp_expert::ExpertMode::RedFist,
                        }
                    )
                    .await?,
                attack::AttackIntentDisposition::Ok,
            );
            let spell = (1..=u32::try_from(deps.spells.source_len())?)
                .filter_map(NonZeroU32::new)
                .find(|index| {
                    deps.spells
                        .indexed(*index)
                        .is_some_and(|spell| spell.key == "candidate:spell/flame_strike")
                })
                .ok_or("qualified test spell")?;
            drive(h, &owner, admitted, spell, requested).await
        };
        let result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.block_on(exercise)));
        rt.block_on(h.cleanup())?;
        result.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}
