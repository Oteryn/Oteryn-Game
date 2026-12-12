use super::prey_fixtures::exchange;
use super::*;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::kill_reward::{DrainOutcome, KillSink, TakeOutcome};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::{
    CommandStatus, attack::AttackIntentDisposition, prey as wire, world_spatial_entities::EntityRef,
};
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
use sha2::{Digest, Sha256};

const RAT: &str = "oteryn:creature.rat";
const OTHER: &str = "oteryn:creature.cave_rat";
const PLAYER_CELL: crate::foundation::MovementLocalPosition =
    crate::foundation::MovementLocalPosition {
        x: 2,
        y: 11,
        floor: -7,
    };
const TARGET_CELL: crate::foundation::MovementLocalPosition =
    crate::foundation::MovementLocalPosition {
        x: 1,
        y: 11,
        floor: -7,
    };

// Crystal 201189f8 src/io/ioprey.cpp:49-62 gives the four grade scales.
// A fresh selection draws in [2, 10].
#[derive(Clone, Copy, PartialEq, Eq)]
enum Bonus {
    Damage = 1,
    Defense = 2,
    Experience = 3,
    Loot = 4,
}

#[test]
fn selected_damage_prey_changes_only_its_race_damage_at_both_grade_endpoints() -> TestResult {
    run_vectors(
        "selected_damage_prey_changes_only_its_race_damage_at_both_grade_endpoints",
        Bonus::Damage,
    )
}

#[test]
fn selected_defense_prey_mitigates_only_its_race_damage_at_both_grade_endpoints() -> TestResult {
    run_vectors(
        "selected_defense_prey_mitigates_only_its_race_damage_at_both_grade_endpoints",
        Bonus::Defense,
    )
}

#[test]
fn selected_experience_prey_changes_only_its_race_award_before_stamina() -> TestResult {
    run_vectors(
        "selected_experience_prey_changes_only_its_race_award_before_stamina",
        Bonus::Experience,
    )
}

#[test]
fn selected_loot_prey_adds_a_roll_only_for_its_race_and_below_the_grade_chance() -> TestResult {
    run_vectors(
        "selected_loot_prey_adds_a_roll_only_for_its_race_and_below_the_grade_chance",
        Bonus::Loot,
    )
}

#[test]
fn rowless_prey_kill_credits_checkpoint_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("rowless-prey-kill", || {
        scenario(Bonus::Experience, 2, true)
    })
}

fn run_vectors(name: &'static str, bonus: Bonus) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            for grade in [2, 10] {
                scenario(bonus, grade, false).map_err(|error| error.to_string())?;
            }
            Ok::<(), String>(())
        })?
        .join()
        .map_err(|_| "Prey combat vector scenario panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(bonus: Bonus, grade: u8, rowless: bool) -> TestResult {
    run(async |admin| {
        reset();
        let h =
            Harness::create_with_admission_seed(admin, "prey_live_vectors", false, false).await?;
        prepare_current_session(&h).await?;
        super::daily_reward_fixtures::epoch(&h, 1).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        // The existing source-world fixture binds native build training to the
        // Character root's content revision; the real vocation writer checks it.
        let (generation, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_source(
                world,
                "content-1",
                Some(include_bytes!(
                    "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
                )),
            )?;
        let active = generation
            .active()
            .ok_or("activated source-world generation")?;
        let native = active.native_gameplay().ok_or("native gameplay")?;
        let room = pin.qualified_room().clone();
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            room.map_revision_digest(),
            (PLAYER_CELL.x, PLAYER_CELL.y, PLAYER_CELL.floor),
        );
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric(20,0),NULL,$4,$5,$6)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(pin.activation_sequence().to_string())
            .bind(pin.identity().server_artifact_digest().as_slice())
            .bind(pin.identity().client_artifact_digest().as_slice())
            .bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        let deps = Dependencies::with_content_and_capacity(
            channel_pin.clone(),
            room.clone(),
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            257,
        )?;
        let actor = deps.actor;
        let session = deps.admitted.game_session_id;
        {
            let mut runtime = deps.runtime.lock().await;
            native
                .install_companion_policies(&mut runtime)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    actor,
                    session,
                    crate::foundation::CharacterLease::new(
                        crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                        2,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
        }
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&room));
        owner.clock_origin = std::time::Instant::now()
            .checked_sub(Duration::from_secs(60))
            .ok_or("owner clock")?;
        {
            let runtime = owner.runtime.lock().await;
            assert!(
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .initialize(
                        &runtime,
                        actor,
                        session,
                        crate::spell::cast::CharacterCastFacts {
                            vocation: crate::spell::Vocation::Monk,
                            level: 50,
                            max_health: 185,
                            ..crate::gameplay_transport::actor_spell::tests::FACTS
                        },
                        (3, 7_000_000),
                        owner.owner_now(),
                    )
                    .is_some()
            );
        }
        let mut admitted = deps.admitted;
        owner.admit_progression_session(&mut admitted).await;
        assert!(owner.progression_binding(session).is_some());
        let current =
            crate::gameplay_transport::character_gameplay_fence::current(&owner, session, false)
                .await
                .ok_or("current character fence")?;
        admitted.item_fence = Some(current.item_fence());
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let offered = crate::gameplay_transport::prey::offered(
            crate::gameplay_transport::capabilities::PRODUCTION_OFFERED_CAPABILITIES,
            true,
        );
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offered, &[1, 6, 140]).ok_or("Prey capabilities")?;
        let formula = native.training_formula().ok_or("training formula")?;
        let choice = crate::gameplay_transport::vocation_choice::vocation_choice_request(
            crate::durability::character_build::BuildOccurrence::from_bytes(id(94))
                .map_err(debug)?,
            crate::durability::character_build::DurableBuildState::default(),
            "monk",
            formula,
            None,
        )
        .map_err(debug)?;
        let current =
            crate::gameplay_transport::character_gameplay_fence::current(&owner, session, false)
                .await
                .ok_or("vocation fence")?;
        owner
            .revision_sequencer
            .acquire(current.character_id)
            .await
            .commit_build(
                owner.root,
                owner.character,
                owner.holder,
                current,
                choice,
                formula,
                None,
            )
            .await
            .map_err(|error| format!("prey loot vocation commit: {error:?}"))?;
        {
            let runtime = owner.runtime.lock().await;
            let mut spells = owner.states.spell_states.lock().await;
            spells
                .get_mut(&runtime, actor, session)
                .ok_or("live spell state")?
                .apply_owner_promotion_transition(true, true, Some(u64::MAX))
                .map_err(debug)?;
        }
        assert!(owner.admit_prey(admitted).await);
        sqlx::query("UPDATE game_character_prey_slots SET creature_list=ARRAY[$1] WHERE slot=1")
            .bind(RAT)
            .execute(&h.pool)
            .await?;
        draw_bonus(&h, session, bonus, grade).await?;
        let select =
            wire::encode_request(&wire::Request::Select { slot: 1, index: 1 }).map_err(debug)?;
        let result = exchange(&owner, &mut admitted, &[(1, &select)]).await?;
        assert_eq!(result[0].0, CommandStatus::Accepted);
        let selection = wire::decode_reply(&result[0].1).map_err(debug)?;
        let percent = match (bonus, grade) {
            (Bonus::Damage, 2) => 9,
            (Bonus::Damage, _) => 25,
            (Bonus::Defense, 2) => 14,
            (Bonus::Defense, _) => 30,
            (_, 2) => 16,
            (_, _) => 40,
        };
        let slot = &selection.slots[0];
        assert_eq!(
            (
                slot.selected.as_str(),
                slot.bonus,
                slot.grade,
                slot.percent,
                slot.hunting_seconds
            ),
            (RAT, bonus as u8, grade, percent, 7200)
        );
        let stored: (String, i16, i16) = sqlx::query_as(
            "SELECT creature_key,grade,bonus_percent FROM game_character_prey_slots WHERE slot=1",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(
            stored,
            (RAT.to_owned(), i16::from(grade), i16::from(percent))
        );
        let kind = match bonus {
            Bonus::Damage | Bonus::Defense => Some(bonus),
            Bonus::Experience | Bonus::Loot => None,
        };
        for (race_index, race) in [RAT, OTHER].into_iter().enumerate() {
            // A bounded sequence of real deaths includes a qualifying draw on both races,
            // so a regression that disables the extra roll cannot pass on an unlucky seed.
            let mut qualifying = false;
            let mut nonqualifying = false;
            for attempt in 0..128_u16 {
                let turn = u16::try_from(race_index)? * 128 + attempt + 1;
                let target = {
                    let mut runtime = owner.runtime.lock().await;
                    let target = runtime
                        .realize_native_qualification_spawn_for_source(
                            turn,
                            channel_pin.clone(),
                            race,
                            TARGET_CELL,
                        )
                        .map_err(debug)?;
                    if attempt == 0
                        && let Some(kind) = kind
                    {
                        check_hit(
                            &owner,
                            &mut runtime,
                            admitted,
                            target.actor,
                            race,
                            kind,
                            grade,
                        )
                        .await?;
                    }
                    runtime
                        .set_test_creature_health(target.actor, 1)
                        .map_err(debug)?;
                    let view = runtime
                        .visible_entities()
                        .creatures
                        .into_iter()
                        .find(|view| view.actor == target.actor)
                        .ok_or("live prey target")?;
                    EntityRef {
                        identity: view.actor.placement_identity(),
                        generation: view.generation,
                    }
                };
                let now = owner.owner_now();
                {
                    let runtime = owner.runtime.lock().await;
                    assert_eq!(
                        owner.states.attack.lock().await.set_target(
                            &runtime,
                            Some(&room),
                            actor,
                            session,
                            now,
                            Some(target),
                            u64::from(turn),
                        ),
                        AttackIntentDisposition::Ok
                    );
                }
                for _ in 0..64 {
                    owner.refresh_attack_weapon(actor, session).await;
                    owner.drain_auto_attacks().await;
                    if owner
                        .states
                        .attack
                        .lock()
                        .await
                        .kills()
                        .has_session(session)
                    {
                        break;
                    }
                    owner.clock_origin = owner
                        .clock_origin
                        .checked_sub(Duration::from_secs(3))
                        .ok_or("advance attack clock")?;
                }
                let (facts, killed_actor, observed_at) = {
                    let attack = owner.states.attack.lock().await;
                    let TakeOutcome::Taken(taken) = attack.kills().take(session, 2) else {
                        return Err(format!("{race} must die to the live attack owner").into());
                    };
                    let entry = taken.entry().ok_or("queued death")?;
                    assert_eq!(entry.creature, race);
                    assert_eq!(entry.prey_checkpoint.is_some(), race == RAT);
                    if bonus == Bonus::Loot {
                        // The real Prey trigger is one extra loot roll, not a quantity boost.
                        // TibiaWiki Prey System, https://tibia.fandom.com/wiki/Prey_System.
                        let hash = Sha256::new()
                            .chain_update(b"oteryn.prey.loot.v1")
                            .chain_update(entry.facts.occurrence)
                            .finalize();
                        let roll = u128::from(u64::from_be_bytes(hash[..8].try_into()?));
                        let triggers = roll * 100 < (1_u128 << 64) * u128::from(percent);
                        qualifying |= triggers;
                        nonqualifying |= !triggers;
                        let base = &native
                            .reward_table()
                            .row(race)
                            .map_err(debug)?
                            .loot_table
                            .entries;
                        let row = entry.row.as_ref().ok_or("frozen loot table")?;
                        let expected = if race == RAT && triggers {
                            [base.as_slice(), base.as_slice()].concat()
                        } else {
                            base.clone()
                        };
                        assert_eq!(row.loot_table.entries, expected, "{race} grade {grade}");
                    }
                    let death = (entry.facts, entry.target, entry.activity_observed_at);
                    if rowless {
                        // Re-submit the physical death through the same owner with no
                        // ordinary reward catalogue. Only the Prey checkpoint is owed.
                        taken.finish();
                    } else {
                        taken.requeue();
                    }
                    death
                };
                if rowless {
                    assert_eq!(reward_counts(&h.pool).await?, (0, 0, 0));
                    for _ in 0..2 {
                        {
                            let mut runtime = owner.runtime.lock().await;
                            let states = owner.states.spell_states.lock().await;
                            let attack = owner.states.attack.lock().await;
                            crate::gameplay_transport::kill_reward::record_creature_kill(
                                &mut runtime,
                                KillSink {
                                    prey: Some(&states),
                                    activity: &[],
                                    queue: attack.kills(),
                                    rewards: &Default::default(),
                                    charms: None,
                                },
                                killed_actor, facts.principal, facts.death_at_ms, observed_at,
                            );
                            let TakeOutcome::Taken(taken) = attack.kills().take(session, 2) else {
                                return Err("rowless Prey settlement must be queued".into());
                            };
                            let entry = taken.entry().ok_or("rowless settlement")?;
                            assert_eq!(entry.facts.occurrence, facts.occurrence);
                            assert_eq!(entry.row.is_none(), true);
                            assert_eq!(entry.prey_checkpoint.is_some(), true);
                            taken.requeue();
                        }
                        drain(&owner, session).await?;
                        assert_eq!(reward_counts(&h.pool).await?, (0, 0, 1));
                        let loot: i64 = sqlx::query_scalar(
                            "SELECT chosen_loot_gold FROM game_character_prey_slots WHERE slot=1",
                        ).fetch_one(&h.pool).await?;
                        assert_eq!(loot, 0);
                    }
                    return Ok(());
                }
                drain(&owner, session).await?;
                if bonus == Bonus::Experience {
                    // Crystal 201189f8 data/events/scripts/player.lua:519-523,627 applies
                    // Prey before stamina. Global uses one final truncation (owner C15).
                    let (raw, stored_bonus, stored_grade, stamina, awarded): (i64, i16, Option<i16>, i32, i64) =
                        sqlx::query_as("SELECT raw_share,prey_percent,prey_grade,stamina_minutes,xp_awarded
                            FROM game_party_kill_xp_members WHERE reward_occurrence_id=encode($1,'hex')::uuid")
                        .bind(facts.occurrence.as_slice()).fetch_one(&h.pool).await?;
                    assert_eq!(
                        raw,
                        native
                            .reward_table()
                            .row(race)
                            .map_err(debug)?
                            .xp_amount
                            .get()
                    );
                    assert_eq!(stamina, 2520);
                    let expected_bonus = if race == RAT { i16::from(percent) } else { 0 };
                    assert_eq!(
                        (stored_bonus, stored_grade),
                        (expected_bonus, (race == RAT).then_some(i16::from(grade)))
                    );
                    let level: i64 = sqlx::query_scalar(
                        "SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
                    ).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
                    assert!((1..=2).contains(&level));
                    // The low-level bonus doubles both grade vectors before green stamina.
                    assert_eq!(awarded, raw * (100 + i64::from(expected_bonus)) * 3 / 100);
                    let before = reward_counts(&h.pool).await?;
                    {
                        let mut runtime = owner.runtime.lock().await;
                        let states = owner.states.spell_states.lock().await;
                        let attack = owner.states.attack.lock().await;
                        crate::gameplay_transport::kill_reward::record_creature_kill(
                            &mut runtime,
                            KillSink {
                                prey: Some(&states),
                                activity: &[],
                                queue: attack.kills(),
                                rewards: native.reward_table(),
                                charms: None,
                            },
                            killed_actor,
                            facts.principal,
                            facts.death_at_ms,
                            observed_at,
                        );
                        assert!(
                            attack.kills().has_session(session),
                            "replayed death reached settlement"
                        );
                    }
                    drain(&owner, session).await?;
                    assert_eq!(reward_counts(&h.pool).await?, before);
                }
                if bonus != Bonus::Loot || (qualifying && nonqualifying) {
                    break;
                }
            }
            if bonus == Bonus::Loot {
                assert!(
                    qualifying && nonqualifying,
                    "{race} must exercise both sides of the loot cutoff"
                );
            }
        }
        Ok(())
    })
}

async fn draw_bonus(h: &Harness, session: GameSessionId, bonus: Bonus, grade: u8) -> TestResult {
    let occurrence =
        crate::gameplay_transport::npc_trade_command::derived(b"prey:command:v1", session, 1);
    let secret = (0..4096_u32)
        .map(|n| Sha256::digest(n.to_be_bytes()))
        .find(|secret| {
            let roll = |ordinal: u64| {
                let hash = Sha256::new()
                    .chain_update(secret)
                    .chain_update(occurrence)
                    .chain_update(b"oteryn.prey.bonus.v1")
                    .chain_update(ordinal.to_be_bytes())
                    .finalize();
                u64::from_be_bytes([
                    hash[0], hash[1], hash[2], hash[3], hash[4], hash[5], hash[6], hash[7],
                ])
            };
            roll(0) % 4 == u64::from(bonus as u8 - 1) && roll(1) % 9 == u64::from(grade - 2)
        })
        .ok_or("fixture entropy for requested bonus and grade")?;
    sqlx::query("UPDATE game_prey_decision_root SET secret=$1")
        .bind(secret.as_slice())
        .execute(&h.pool)
        .await?;
    Ok(())
}

async fn check_hit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
    admitted: AdmittedSession,
    creature: ExactActorRef,
    race: &str,
    bonus: Bonus,
    grade: u8,
) -> TestResult {
    use crate::foundation::{CommandId, CommandRef};
    use crate::spell::combat_batch::{OwnerCombatBatch, OwnerCombatChange, OwnerCombatEffect};
    let actor = admitted.runtime_actor.ok_or("live player")?;
    let session = admitted.game_session_id;
    let now = owner.owner_now();
    let mut states = owner.states.spell_states.lock().await;
    if bonus == Bonus::Defense {
        // Crystal 201189f8 src/creatures/combat/combat.cpp:905-908,931-944
        // puts the reduction after block and before HP. Use a post-block amount of 37.
        let amount =
            states.source_incoming_magnitude(runtime, creature, actor, session, 37, now.get());
        let expected = match (race == RAT, grade) {
            (false, _) => 37,
            (true, 2) => 32,
            (true, _) => 26,
        };
        assert_eq!(amount, expected);
        return Ok(());
    }

    // Crystal 201189f8 src/creatures/combat/combat.cpp:905-928 orders Prey after
    // block and before secondary damage modifiers and HP. PREY0 §7 rounds the native
    // positive damage contribution up. Thirteen post-block damage tests the fraction.
    let lease = runtime
        .bound_attacker_lease(actor, session)
        .map_err(debug)?;
    let mut batch = OwnerCombatBatch {
        caster: actor,
        attacker: lease.character_id(),
        current_lease_generation: lease.generation(),
        command: CommandRef::new(
            session,
            CommandId::new(if race == RAT { 70 } else { 71 }).map_err(debug)?,
        ),
        occurrence: crate::foundation::runtime_actor_spell_types::SpellOccurrenceBinding {
            id: format!("p03:prey-hit:{race}"),
            revisions: ["rules:1", "content:1", "world:1", "formula:1", "sim:1"].map(str::to_owned),
        },
        binding: b"p03:post-block-hit".to_vec(),
        anchor: None,
        now_us: Some(now),
        now_ms: now.get() / 1000,
        deferred: None,
        effects: vec![OwnerCombatEffect {
            target: creature,
            sub_ordinal: 0,
            change: OwnerCombatChange::Damage {
                target_atom: race.into(),
                magnitude: 13,
            },
        }],
    };
    crate::gameplay_transport::task_board::bounty_talisman::apply_spell_bonuses_with_leech(
        runtime,
        &mut batch,
        &Default::default(),
        &GameplayDecisionRoot::from_bytes([9; 32]),
        DecisionOccurrenceId::from_bytes([8; 16]),
        &mut [],
        (&states, None),
    )
    .ok_or("resolve live creature damage modifiers")?;
    let before = runtime
        .live_creature_health(creature)
        .ok_or("live health")?;
    let staged = runtime.stage_spell_batch(&batch).map_err(debug)?;
    let proof =
        crate::gameplay_transport::actor_spell::stage_player_batch(runtime, &states, &batch, None)
            .map_err(debug)?;
    let receipt = crate::gameplay_transport::actor_spell::commit_owner_batch(
        runtime,
        &mut states,
        staged,
        Some(proof),
    )
    .map_err(debug)?;
    assert!(receipt.applied);
    let expected = match (race == RAT, grade) {
        (false, _) => 13,
        (true, 2) => 15,
        (true, _) => 17,
    };
    assert_eq!(
        runtime.live_creature_health(creature),
        Some(before - expected)
    );
    Ok(())
}

async fn drain(owner: &ComposedFreshAdmission<'_, '_, '_>, session: GameSessionId) -> TestResult {
    for _ in 0..8 {
        if owner.drain_kill_rewards(session).await == DrainOutcome::Drained {
            assert!(
                !owner
                    .states
                    .attack
                    .lock()
                    .await
                    .kills()
                    .has_session(session)
            );
            return Ok(());
        }
        owner.root.maintain_ready_once().await.map_err(debug)?;
    }
    Err("the Prey kill did not settle".into())
}

async fn reward_counts(pool: &sqlx::PgPool) -> TestResult<(i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_xp_receipts),
                (SELECT count(*) FROM game_item_mint_receipts),
                (SELECT chosen_kills FROM game_character_prey_slots WHERE slot=1)",
    )
    .fetch_one(pool)
    .await?)
}
