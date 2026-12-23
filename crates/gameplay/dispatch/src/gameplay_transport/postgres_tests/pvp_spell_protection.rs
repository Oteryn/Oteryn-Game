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
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::rune_use_bridge::test_faults::take_pair_reads;
use crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities;
use oteryn_protocol_oteryn::{actor_spell, attack, pvp_expert};

const FIRST_RING: u8 = 183;
const SECOND_CHARACTER: u8 = 102;
const SECOND_SESSION: u8 = 112;
const SECOND_RING: u8 = 186;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Case {
    Ring,
    Armor,
    Dodge,
    Area,
    Bystander,
}

impl Case {
    fn two_players(self) -> bool {
        matches!(self, Self::Area | Self::Bystander)
    }
}

#[test]
fn geared_pvp_spell_spends_might_ring_charge() -> TestResult {
    large_stack(|| scenario(Case::Ring))
}

#[test]
fn geared_pvp_spell_damage_respects_armor() -> TestResult {
    large_stack(|| scenario(Case::Armor))
}

#[test]
fn geared_pvp_spell_ruse_dodge_preserves_might_ring_charge() -> TestResult {
    large_stack(|| scenario(Case::Dodge))
}

#[test]
fn geared_pvp_area_spell_spends_charges_on_two_defenders() -> TestResult {
    large_stack(|| scenario(Case::Area))
}

/// ARCH-SPELL-LOCK-2 §1.5: a player in view that the spell cannot hit costs no read.
#[test]
fn a_pvp_spell_reads_only_the_player_it_hits() -> TestResult {
    large_stack(|| scenario(Case::Bystander))
}

fn scenario(case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run(async move |admin| {
        let h = Harness::create_with_admission_seed(
            admin,
            match case {
                Case::Armor => "spell_armor",
                Case::Ring => "spell_ring",
                Case::Dodge => "spell_ruse",
                Case::Area => "spell_two_defenders",
                Case::Bystander => "spell_bystander",
            },
            false,
            false,
        )
        .await?;
        eprintln!("pvp spell protection DB ready ({case:?})");
        prepare_current_session(&h).await?;
        h.seed_pvp_target().await?;
        observer::admit(&h).await?;
        if case.two_players() {
            admit_second_defender(&h).await?;
        }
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
        let capacity = if case.two_players() { 3 } else { 2 };
        let mut deps = Dependencies::with_content_and_capacity(
            cp,
            room.clone(),
            native.spell_book().clone(),
            capacity,
        )?;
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
        let second = if case.two_players() {
            let second =
                observer::initialize_peer(&deps, &owner, SECOND_CHARACTER, SECOND_SESSION).await?;
            let second_session = GameSessionId::decode(&id(SECOND_SESSION)).map_err(debug)?;
            wait_for_login_protection_to_expire(&h.pool, second_session).await?;
            {
                let mut runtime = deps.runtime.lock().await;
                let before = runtime.read_actor_position(second).map_err(debug)?;
                let mut movement = runtime.borrow_movement_position();
                let next = movement
                    .commit_adjacent(before, MovementLocalPosition { x: 3, y: 12, floor })
                    .map_err(debug)?;
                movement
                    .commit_cardinal(next, MovementLocalPosition { x: 3, y: 13, floor })
                    .map_err(debug)?;
            }
            seed_equipment(&h, native, case, SECOND_CHARACTER, SECOND_RING).await?;
            Some((
                (second, second_session),
                health(&owner, (second, second_session)).await?,
            ))
        } else {
            None
        };
        let armor = seed_equipment(&h, native, case, 101, FIRST_RING).await?;
        if case == Case::Armor {
            let effects = owner
                .read_admission_effects(target_session)
                .await
                .map_err(|()| "read defender equipment effects")?
                .ok_or("defender equipment effects")?;
            let runtime = owner.runtime.lock().await;
            owner
                .install_admission_suppressions(&runtime, target, target_session, Some(effects))
                .await
                .ok_or("install defender equipment effects")?;
            assert!(armor > 0);
        }
        let (before, command) = {
            let runtime = deps.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let state = states
                .get_mut(&runtime, target, target_session)
                .ok_or("target")?;
            assert_eq!(state.equipped_armor(), armor);
            let command = if case == Case::Dodge {
                let mut offence = state.equipped_offence();
                offence.armor_tier = 10;
                state.install_equipped_offence(offence);
                (2..1000)
                    .find(|command| {
                        use crate::gameplay_transport::actor_spell::native_combat_cast::{
                            cast_occurrence_bytes, cast_occurrence_id,
                        };
                        let occurrence =
                            cast_occurrence_id(cast_occurrence_bytes(actor, session, *command));
                        crate::spell::actor_conditions::ruse_dodges(
                            &runtime,
                            target,
                            state,
                            occurrence.as_bytes(),
                            0,
                        )
                    })
                    .ok_or("deterministic Ruse command")?
            } else {
                2
            };
            (state.vitals().health, command)
        };
        let key = match case {
            Case::Armor => "candidate:spell/physical_strike",
            Case::Area => "candidate:spell/ice_wave",
            Case::Ring | Case::Dodge | Case::Bystander => "candidate:spell/flame_strike",
        };
        take_pair_reads();
        cast(&deps, &owner, (actor, session), command, key).await?;
        // The preparation and the harm record each ask about every player that is hit.
        assert_eq!(
            take_pair_reads(),
            (if case == Case::Area { 4 } else { 2 }, 0)
        );
        if let Some((second, second_before)) = second {
            if case == Case::Bystander {
                assert_eq!(health(&owner, second).await?, second_before);
            } else {
                assert_area_commit(
                    &h,
                    &owner,
                    [((target, target_session), before), (second, second_before)],
                )
                .await?;
                drop(owner);
                drop(authority);
                drop(seal);
                return h.cleanup().await;
            }
        }
        let damage: i32 = sqlx::query_scalar("SELECT damage FROM game_character_pvp_harm")
            .fetch_one(&h.pool)
            .await?;
        let after = {
            let runtime = deps.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            states
                .get(&runtime, target, target_session)
                .ok_or("target")?
                .vitals()
                .health
        };
        assert_eq!(before - after, u32::try_from(damage)?);
        match case {
            Case::Area => return Err("area fixture requires its second defender".into()),
            Case::Armor => {
                assert!(
                    (1..=6).contains(&damage),
                    "Chain Armor must reduce Physical Strike damage, got {damage}"
                );
            }
            Case::Ring | Case::Dodge | Case::Bystander => {
                let receipts: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM game_pvp_swing_charge_writes")
                        .fetch_one(&h.pool)
                        .await?;
                if case == Case::Dodge {
                    assert_eq!(
                        (damage, charges(&h, FIRST_RING).await?, receipts),
                        (0, 2, 0)
                    );
                } else {
                    assert!(damage > 0, "the protected spell must still hit");
                    assert_eq!((charges(&h, FIRST_RING).await?, receipts), (1, 1));
                }
            }
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

type Player = (ExactActorRef, GameSessionId);

async fn cast(
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    (actor, session): Player,
    command: u64,
    key: &str,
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
                    .is_some_and(|(s, active)| active && s.key == key)
            })
        })
        .ok_or("fixture spell")?;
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
        .cast_spell_completion(actor, session, command, cast)
        .await
        .ok_or("native spell did not return a completion")?;
    assert_eq!(outcome.disposition, actor_spell::SpellCastDisposition::Cast);
    Ok(())
}

async fn seed_equipment(
    h: &Harness,
    native: &crate::content::native_gameplay::NativeGameplayState,
    case: Case,
    character: u8,
    item: u8,
) -> TestResult<u32> {
    use crate::content::ReferenceItemField::Known;
    let (item_id, slot) = if case == Case::Armor {
        (3358, 2_i16)
    } else {
        (3048, 8_i16)
    };
    let policy = native
        .item_policy_for_source_id(item_id)
        .ok_or("fixture item policy")?;
    let record = policy.record();
    let definition = &record.production_definition;
    let armor = if let Known(protection) = &record.semantics.protection
        && let Known(points) = protection.armor
    {
        u32::try_from(points.0)?
    } else {
        0
    };
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,1,1,encode($5,'hex')::uuid)")
        .bind(id(item).as_slice()).bind(id(42).as_slice()).bind(&definition.production_key).bind(&definition.revision_ref).bind(id(item + 1).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,$5,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(id(character).as_slice()).bind(id(item).as_slice()).bind(id(42).as_slice()).bind(id(item + 2).as_slice()).bind(slot).execute(&mut *tx).await?;
    if case != Case::Armor {
        sqlx::query("INSERT INTO game_item_timed_states(item_instance_id,charges,state_revision) VALUES(encode($1,'hex')::uuid,2,1)")
        .bind(id(item).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(armor)
}

async fn charges(h: &Harness, item: u8) -> TestResult<i32> {
    Ok(sqlx::query_scalar(
        "SELECT charges FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(item).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn admit_second_defender(h: &Harness) -> TestResult {
    let account = id(122);
    sqlx::query("INSERT INTO game_character_account_guards VALUES (encode($1,'hex')::uuid)")
        .bind(account.as_slice())
        .execute(&h.pool)
        .await?;
    sqlx::query(
        "INSERT INTO game_character_roots
           (character_id, account_id, world_id, lifecycle, character_revision, profile_revision,
            ruleset_revision, content_revision, starter_template_revision, name, sex, creation_vocation)
         SELECT encode($1,'hex')::uuid, encode($2,'hex')::uuid, world_id, lifecycle, 1,
                profile_revision, ruleset_revision, content_revision, starter_template_revision,
                'Fixture Wave Defender', 2, 'knight'
         FROM game_character_roots WHERE character_id=encode($3,'hex')::uuid",
    )
    .bind(id(SECOND_CHARACTER).as_slice())
    .bind(account.as_slice())
    .bind(id(101).as_slice())
    .execute(&h.pool)
    .await?;
    super::boss_rewards_fixtures::privacy::seed_peer_creation(h, SECOND_CHARACTER - 100).await?;
    observer::admit_peer(
        h,
        SECOND_CHARACTER,
        SECOND_SESSION,
        SECOND_SESSION,
        Some([SECOND_SESSION; 32]),
    )
    .await?;
    Ok(())
}

async fn health(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    (actor, session): Player,
) -> TestResult<u32> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    Ok(states
        .get(&runtime, actor, session)
        .ok_or("defender")?
        .vitals()
        .health)
}

async fn assert_area_commit(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    players: [(Player, u32); 2],
) -> TestResult {
    type ChargeReceipt = (Vec<u8>, Vec<u8>, Vec<u8>, i32);
    let receipts: Vec<ChargeReceipt> = sqlx::query_as(
        "SELECT uuid_send(w.victim), uuid_send(w.victim_session), uuid_send(w.item_instance_id), h.damage
           FROM game_pvp_swing_charge_writes w
           JOIN game_character_pvp_harm h USING (game_session_id, command_id, ordinal, victim, created_xact_id)
           JOIN game_spell_item_receipts r USING (game_session_id, command_id, created_xact_id)
          WHERE h.field_occurrence = ''::bytea AND r.swing_ordinal IS NULL AND r.cause_kind = 0
          ORDER BY w.victim",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(receipts.len(), 2);
    for (((player, before), (character, item)), (victim, session, ring, damage)) in players
        .into_iter()
        .zip([(101, FIRST_RING), (SECOND_CHARACTER, SECOND_RING)])
        .zip(receipts)
    {
        assert_eq!(victim.as_slice(), id(character));
        assert_eq!(session.as_slice(), player.1.as_bytes());
        assert_eq!(ring.as_slice(), id(item));
        assert_eq!(charges(h, item).await?, 1);
        assert!(damage > 0);
        assert_eq!(
            before.checked_sub(health(owner, player).await?),
            Some(u32::try_from(damage)?)
        );
    }
    Ok(())
}
