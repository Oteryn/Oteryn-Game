//! Live PvP lock publication and equipped defender mitigation.
use super::appearance_change_postgres_fixtures::observer_visibility_tests as observer;
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::fixture::{Harness, debug, id, run};
use super::item_look_fixtures::large_stack;
use super::pvp_live_fixtures::wait_for_login_protection_to_expire;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::foundation::{
    ChannelContentPin, CharacterLease, ExactActorRef, GameSessionId, MovementLocalPosition,
    RuntimeScopeRefV1,
};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities;
use crate::gameplay_transport::{ComposedFreshAdmission, pvp_live};
use oteryn_gameplay_domain::domain::condition::{ConditionValues, DotElement};
use oteryn_gameplay_foundation::foundation::condition::{
    ApplicationFacts, ConditionDefinition, ConditionLineage, ConditionSourceKind,
};
use oteryn_protocol_oteryn::{actor_spell, attack, pvp_expert};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, SemanticTimeMicros,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    WarSpell,
    FieldRuse,
    FieldDrownRuse,
    FieldHold,
}

impl Case {
    fn tag(self) -> &'static str {
        match self {
            Self::WarSpell => "live_war_spell",
            Self::FieldRuse => "field_ruse_charge",
            Self::FieldDrownRuse => "field_drown_ruse",
            Self::FieldHold => "field_hold",
        }
    }
}

#[test]
fn war_spell_publishes_both_pz_locks_during_retaliation() -> TestResult {
    large_stack(|| scenario(Case::WarSpell))
}

#[test]
fn ruse_dodge_keeps_field_protection_charge() -> TestResult {
    large_stack(|| scenario(Case::FieldRuse))
}

#[test]
fn ruse_dodges_underwater_tick_with_player_field_active() -> TestResult {
    large_stack(|| scenario(Case::FieldDrownRuse))
}

fn scenario(case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, case.tag(), false, false).await?;
        prepare_current_session(&h).await?;
        h.seed_pvp_target().await?;
        observer::admit(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let source = include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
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
        let mut deps = Dependencies::with_content(cp, room.clone(), native.spell_book().clone())?;
        deps.combat_room = Some(room);
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
            &[11, 30],
            RuntimeScopeRefV1::channel(world, deps.admitted.channel_id),
            1,
            "policy-1",
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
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
                    occurrence: ExperienceRewardOccurrence::from_bytes(id(91)).map_err(debug)?,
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
        let (actor, target) = ((actor, session), (target, target_session));
        match case {
            Case::WarSpell => {
                seed_retaliation_in_war(&h, &owner, actor, target).await?;
                cast(&deps, &owner, actor).await?;
                let stored: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM game_character_pvp_state WHERE pz_block_until > clock_timestamp()"
                ).fetch_one(&h.pool).await?;
                assert_eq!(stored, 2, "the war hit durably PZ-locks both actors");
                let states = owner.states.spell_states.lock().await;
                let now = owner.owner_now();
                let live = [actor, target]
                    .map(|(actor, session)| pvp_live::pz_blocked(&states, actor, session, now));
                assert_eq!(
                    live,
                    [true, true],
                    "both actors must be PZ-locked before a durable refresh"
                );
            }
            Case::FieldHold => {
                seed_ring(&h, native).await?;
                let (now, before) = seed_field_pulse(&owner, actor, target, false).await?;
                let stood = {
                    let mut tick =
                        std::pin::pin!(owner.tick_spell_periodic_at(target.0, target.1, now));
                    // The tick reads its tile now. The Channel comes to a stand meanwhile.
                    assert!(
                        std::future::poll_fn(|context| {
                            std::task::Poll::Ready(tick.as_mut().poll(context).is_pending())
                        })
                        .await,
                        "the tick waits for its read"
                    );
                    owner.states.input_gate.stand_still();
                    tick.await
                };
                assert!(stood.is_none(), "nobody is hurt while the Channel stands");
                let harms: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_harm")
                    .fetch_one(&h.pool)
                    .await?;
                let states = owner.states.spell_states.lock().await;
                let runtime = deps.runtime.lock().await;
                let health = states
                    .get(&runtime, target.0, target.1)
                    .ok_or("defender")?
                    .vitals()
                    .health;
                assert_eq!((harms, health), (0, before));
            }
            Case::FieldRuse | Case::FieldDrownRuse => {
                seed_ring(&h, native).await?;
                let underwater = case == Case::FieldDrownRuse;
                let (now, before) = seed_field_pulse(&owner, actor, target, underwater).await?;
                let (_, vitals) = owner
                    .tick_spell_periodic_at(target.0, target.1, now)
                    .await
                    .ok_or("periodic PvP field did not commit")?;
                let damage: Option<i32> = sqlx::query_scalar(
                    "SELECT damage FROM game_character_pvp_harm WHERE octet_length(field_occurrence)=32"
                ).fetch_optional(&h.pool).await?;
                assert_eq!(
                    (vitals.health, damage),
                    (before, if underwater { None } else { Some(0) }),
                    "Ruse dodged the due tick without treating drowning as PvP"
                );
                assert_eq!(
                    charges(&h).await?,
                    2,
                    "a dodged pulse must not consume a charge"
                );
            }
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

#[test]
fn a_player_field_commits_nothing_once_the_channel_stands_still() -> TestResult {
    large_stack(|| scenario(Case::FieldHold))
}

type Player = (ExactActorRef, GameSessionId);

async fn cast(
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    (actor, session): Player,
) -> TestResult {
    let modes = pvp_expert::ExpertFightModes {
        modes: attack::FightModes {
            secure: false,
            ..attack::FightModes::DEFAULT
        },
        expert: pvp_expert::ExpertMode::RedFist,
    };
    assert_eq!(
        owner.expert_fight_modes(actor, session, 1, modes).await?,
        attack::AttackIntentDisposition::Ok
    );
    let spell = (1..=deps.spells.source_len())
        .find_map(|i| {
            std::num::NonZeroU32::new(u32::try_from(i).ok()?).filter(|i| {
                deps.spells
                    .source_indexed(*i)
                    .is_some_and(|(s, active)| active && s.key == "candidate:spell/flame_strike")
            })
        })
        .ok_or("flame strike")?;
    let cast = actor_spell::SpellCastIntent {
        spell,
        target: actor_spell::SpellTarget::Position(actor_spell::SpellTargetPosition {
            x: 2,
            y: 12,
            floor: -7,
        }),
        aim_at_target: true,
    };
    let outcome = owner
        .cast_spell_completion(actor, session, 2, cast)
        .await
        .ok_or("native spell did not return a completion")?;
    assert_eq!(outcome.disposition, actor_spell::SpellCastDisposition::Cast);
    Ok(())
}

async fn seed_ring(
    h: &Harness,
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult {
    let definition = &native
        .item_policy_for_source_id(3048)
        .ok_or("Might Ring")?
        .record()
        .production_definition;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,1,1,encode($5,'hex')::uuid)")
        .bind(id(183).as_slice()).bind(id(42).as_slice()).bind(&definition.production_key).bind(&definition.revision_ref).bind(id(184).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,8,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(id(101).as_slice()).bind(id(183).as_slice()).bind(id(42).as_slice()).bind(id(185).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_timed_states(item_instance_id,charges,state_revision) VALUES(encode($1,'hex')::uuid,2,1)")
        .bind(id(183).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn charges(h: &Harness) -> TestResult<i32> {
    Ok(sqlx::query_scalar(
        "SELECT charges FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(183).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn seed_retaliation_in_war(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    (actor, _): Player,
    (target, _): Player,
) -> TestResult {
    use crate::domain::{CharacterId, guild::GuildId};
    use crate::durability::guild_chat_fixture as seed;

    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (guild, character, name) in [(80, 41, "Western Guild"), (81, 101, "Eastern Guild")] {
        let account: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(account_id) FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(character).as_slice()).fetch_one(&mut *tx).await?;
        seed::initial_guild_on_connection(
            &mut tx,
            GuildId::from_bytes(id(guild)).map_err(debug)?,
            id(42),
            name,
            CharacterId::from_bytes(id(character)).map_err(debug)?,
            account.try_into().map_err(|_| "account UUID")?,
        )
        .await?;
    }
    sqlx::query(
        "INSERT INTO game_guild_wars(war_id,world_id,declaring_guild,opposing_guild,state,frag_limit,duration_days,declared_at,started_at,ends_at)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,2,10,7,1,1,9999999999999)"
    ).bind(id(82).as_slice()).bind(id(42).as_slice()).bind(id(80).as_slice()).bind(id(81).as_slice()).execute(&mut *tx).await?;
    let generation = owner
        .runtime
        .lock()
        .await
        .binding()
        .scope_generation()
        .get();
    sqlx::query(
        "INSERT INTO game_character_pvp_aggression(attacker,target,until_at,scope_generation,attacker_placement,target_placement)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,clock_timestamp()+interval '60 seconds',$3::text::numeric,$4,$5)"
    ).bind(id(101).as_slice()).bind(id(41).as_slice()).bind(generation.to_string())
        .bind(target.placement_identity().as_slice()).bind(actor.placement_identity().as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn seed_field_pulse(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    (source, source_session): Player,
    (target, target_session): Player,
    underwater: bool,
) -> TestResult<(SemanticTimeMicros, u32)> {
    let runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let applied = owner.owner_now().get().div_ceil(1000) * 1000;
    if underwater {
        assert!(states.stage_underwater_step(
            &runtime,
            target,
            target_session,
            applied,
            false,
            true
        ));
    }
    let state = states
        .get_mut(&runtime, target, target_session)
        .ok_or("defender")?;
    let mut offence = state.equipped_offence();
    offence.armor_tier = 10;
    state.install_equipped_offence(offence);
    let installed = state.owned_conditions().clone();
    let digest = runtime.content_pin().server_artifact_digest();
    let lineage = ConditionLineage {
        source_character: id(41),
        source_session: *source_session.as_bytes(),
        source_lease_generation: 2,
        source_actor_placement: source.placement_identity(),
        source_scope_generation: runtime.binding().scope_generation().get(),
        source_content_digest: digest,
        source_catalog_digest: digest,
        source_creation_command: 1,
    };
    let definition = ConditionDefinition::new(
        "fixture.fire_field",
        1,
        ConditionValues::DamageOverTime {
            element: DotElement::Fire,
            total_min: 40,
            total_max: 40,
            per_tick: 40,
            interval_ms: if underwater { 5000 } else { 1000 },
            delayed: true,
        },
    )
    .ok_or("fire field condition")?;
    let mut next = installed.clone();
    next.apply_with_lineage(
        &definition,
        Some("player:field:fixture".into()),
        ConditionSourceKind::Field,
        &[],
        &ApplicationFacts {
            now: applied,
            base_speed: u16::try_from(state.owned_base_speed())?,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: &GameplayDecisionRoot::from_bytes(digest),
            occurrence: DecisionOccurrenceId::from_bytes(id(70)),
        },
        &lineage,
    )
    .map_err(debug)?;
    state
        .apply_batch_conditions(&installed, &next)
        .map_err(debug)?;
    let due = applied + if underwater { 4_000_000 } else { 1_000_000 };
    let dodge = (due..due + 1000)
        .find(|now| {
            let facts = oteryn_gameplay_foundation::foundation::condition::TickFacts {
                in_protection_zone: false,
                standing_on_field: None,
            };
            crate::spell::actor_conditions::stage_source_owner_cycle(
                state,
                SemanticTimeMicros::from_micros(*now),
                Some(facts),
                None,
            )
            .is_ok_and(|cycle| {
                cycle.is_some_and(|cycle| {
                    cycle.combat_ticks.iter().any(|tick| {
                        crate::gameplay_transport::paced_movement::underwater_drown::is_environment_drown(&tick.provenance) == underwater
                    })
                        && crate::spell::actor_conditions::ruse_dodges(
                            &runtime,
                            target,
                            &cycle.next,
                            &now.to_le_bytes(),
                            cycle.next.revision(),
                        )
                })
            })
        })
        .ok_or("deterministic Ruse success")?;
    Ok((
        SemanticTimeMicros::from_micros(dodge),
        state.vitals().health,
    ))
}
