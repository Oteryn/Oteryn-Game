#![allow(clippy::expect_used)]

use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use crate::bestiary_postgres_harness::{
    self as fixture, CHANNEL, Harness, TestResult, WORLD, debug, id,
};

use crate::foundation::{
    ChannelId, ChannelRuntimeV1, CommandId, CommandRef, MovementLocalPosition, PartyAction, WorldId,
};

use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{AdmittedSession, FirstEntryOutcome, SessionContinuity},
    kill_reward::DrainOutcome,
};

use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};

use std::time::Duration;

use tokio::sync::Mutex;

/// Swing draws come from the content-pinned decision root, so any content change reshuffles
/// how many 3-second passes a kill takes. The budget only bounds the loop; every assertion
/// on who hit, who earned and how awards serialize is unchanged.
const REAL_SWING_PASSES: u32 = 256;

#[derive(Clone, Copy)]
pub(super) enum Case {
    Stamina,
    ClientStamina,
    Offence,
    Shared,
    Modifiers,
    Inactive,
    Replay,
    Pz,
    Rollback,
    Concurrent,
    Exhausted,
    Foreign,
    Stale,
    OneHit,
    PzContention,
    Eqmod2,
    EngencHits,
    ForgeReplay,
    ForgeFree,
    ForgeIdle,
    ForgeAllFree,
    ForgeNoShared,
    EliteNoShared,
    ForgeStale,
    ForgeRollback,
    ForgeFar,
    ForgeForeign,
    TaskBoardParty,
    TaskBoardForeign,
    TaskBoardTalisman,
    TaskBoardUnbound,
    TaskBoardPrechange,
    TaskBoardOrdered,
    SoulWarTerminal,
    CharmCarnage,
    CharmIncoming,
    CharmNumb,
    CharmCleanse,
    CharmCripple,
    CharmFatalHold,
    CharmMana,
    CharmBless,
    CharmParry,
    T94,
    CharmSecondary,
    CorpseFree,
    CakeWorldBonus,
    CakeWorldBonusExpired,
    CakeKillBeforeActivation,
    CakeKillBeforeExpiry,
    ForgeSliver,
    BewitchedSuccess,
    BewitchedMissedRound,
    ForgeDoubleLoot,
    ForgeReducedLoot,
    ForgeBoostedExhausted,
    ForgeBoostedExhaustedDoubleLoot,
    ForgeDuplexRetry,
    CriticalHit,
    FatalHit,
    PerfectShot,
    DoubleExperience,
    EventModifiers,
    PartyLoot,
    PartyLootShared,
    PartyLootInactive,
    PartyLootLock,
    PartyLootReconnect,
    PartyLootModeChanged,
    PartyLootReceiptWait,
    PartyLootRetry,
    ExaltationOverload,
    SharedListed,
    ModifiersListed,
    SharedLostListed,
    SharedLeftListed,
}

impl Case {
    fn party_loot(self) -> bool {
        matches!(
            self,
            Self::PartyLoot | Self::PartyLootShared | Self::PartyLootRetry | Self::PartyLootInactive | Self::PartyLootLock
                | Self::PartyLootReconnect | Self::PartyLootModeChanged | Self::PartyLootReceiptWait
        )
    }
    fn forge(self) -> bool {
        matches!(
            self,
            Self::ForgeReplay
                | Self::ForgeFree
                | Self::ForgeIdle
                | Self::ForgeAllFree
                | Self::ForgeNoShared
                | Self::EliteNoShared
                | Self::ForgeStale
                | Self::ForgeRollback
                | Self::ForgeFar
                | Self::ForgeSliver
                | Self::ForgeForeign
                | Self::ExaltationOverload
        )
    }
    /// Cases that settle a shared kill need the second member's committed activity. Its
    /// real swings are staged before the leader's, so the content-seeded draws can never
    /// let the leader kill the rat before the ally has landed a hit.
    fn staged_ally(self) -> bool {
        matches!(
            self,
            Self::Shared
                | Self::CakeWorldBonus
                | Self::CakeWorldBonusExpired
                | Self::CakeKillBeforeActivation
                | Self::CakeKillBeforeExpiry
                | Self::Modifiers
                | Self::Replay
                | Self::Rollback
                | Self::Exhausted
                | Self::PzContention
                | Self::ForgeReplay
                | Self::ForgeRollback
                | Self::ExaltationOverload
        )
    }
}

pub(super) const OVERLOAD_START: i64 = 1_893_456_000;

pub(super) fn overload_schedule() -> TestResult<Schedule> {
    Ok(Schedule::parse(
        r#"{"events":[{"name":"Exaltation Overload","startdate":"01/01/2030",
            "enddate":"01/01/2030","ingame":{"exaltation_overload":"october_2026"}}]}"#,
    ).map_err(debug)?)
}

pub(super) fn run(case: Case) -> TestResult {
    // Without the PostgreSQL route the case skips, as the other dispatch PostgreSQL tests do.
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    run_with_admin(case, admin)
}

pub(super) fn run_with_admin(case: Case, admin: String) -> TestResult {
    std::thread::Builder::new()
        .name("party-xp-pg".into())
        .stack_size(64 << 20)
        .spawn(move || {
            // Party, Cake, and Forge assertions use neutral scheduled rates.
            let _event_clock = test_clock::set(Schedule::default(), 0);
            fixture::runtime()
                .map_err(|e| e.to_string())?
                .block_on(async move {
                    // One tag per case: the tag names the database and the retained
                    // recovery directory, which concurrent cases must not share.
                    let tag = format!("party_xp_{}", case as u8);
                    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
                    let (controller, pin) = if matches!(case, Case::Eqmod2 | Case::CharmSecondary | Case::PerfectShot) {
                        super::equipment_mods_fixtures::activate(world)?
                    } else if matches!(case, Case::CorpseFree) {
                        crate::content::native_gameplay::test_support::activated_corpse_free_rat_fixture(
                            world,
                            include_bytes!("../../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"),
                        )
                    } else {
                        let source_world = Some(include_bytes!(
                            "../../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
                        ).as_slice());
                        if case.party_loot() {
                            let mut loot: serde_json::Value = serde_json::from_slice(
                                &super::forge_creature_fixtures::rat_loot_that_misses()?,
                            )?;
                            let rat = loot["tables"].as_array_mut().ok_or("loot tables")?.iter_mut()
                                .find(|table| table["identity"]["key"] == "oteryn:loot.creature.rat")
                                .ok_or("Rat loot table")?;
                            let coin = rat["entries"].as_array_mut().ok_or("Rat drops")?.iter_mut()
                                .find(|entry| entry["item"]["key"] == crate::domain::currency::Coin::Gold.production_key())
                                .ok_or("Rat coin drop")?;
                            coin["probability_ppm"] = 1_000_000.into();
                            crate::content::native_gameplay::test_support::activated_with_custom_loot_tables(
                                world, source_world, Some(&serde_json::to_vec(&loot)?),
                            )
                        } else if matches!(case, Case::ForgeDuplexRetry) {
                            crate::content::native_gameplay::test_support::activated_with_custom_loot_tables(
                                world, source_world, Some(&super::forge_creature_fixtures::rat_loot_that_misses()?),
                            )
                        } else {
                            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                                world, source_world,
                            )
                        }
                    };
                    let h = Harness::create(admin, &tag, false).await?;
                    eprintln!("PARTY-XP-1 POSTGRES_DATABASE_STARTED case={tag}");
                    let started = std::time::Instant::now();
                    let result = scenario(&h, case, &controller, &pin).await;
                    h.cleanup().await?;
                    eprintln!(
                        "PARTY-XP-1 POSTGRES_CASE_COMPLETED case={tag} elapsed_seconds={:.2}",
                        started.elapsed().as_secs_f64()
                    );
                    result
                })
                .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "party XP PG thread panicked")?
        .map_err(Into::into)
}

async fn scenario(
    h: &Harness,
    case: Case,
    controller: &crate::content::ContentActivationController,
    pin: &crate::content::NativeEntryContentPin,
) -> TestResult {
    let cake_world_bonus = matches!(case, Case::CakeWorldBonus | Case::CakeWorldBonusExpired);
    let cake_kill_before_activation = matches!(case, Case::CakeKillBeforeActivation);
    let cake_kill_before_expiry = matches!(case, Case::CakeKillBeforeExpiry);
    let cake_xp_active = matches!(case, Case::CakeWorldBonus | Case::CakeKillBeforeExpiry);
    let cake_case = cake_world_bonus || cake_kill_before_activation || cake_kill_before_expiry;
    let task_board_case = case;
    let t94_case = matches!(case, Case::T94);
    let forge_boosted_exhausted = matches!(
        case, Case::ForgeBoostedExhausted | Case::ForgeBoostedExhaustedDoubleLoot
    );
    let event_modifiers = matches!(case, Case::EventModifiers);
    let double_experience = matches!(case, Case::DoubleExperience);
    let _overload_clock = matches!(case, Case::ExaltationOverload)
        .then(|| overload_schedule().map(|schedule| test_clock::set(schedule, OVERLOAD_START)))
        .transpose()?;
    let event_rate = match case {
        Case::DoubleExperience | Case::EventModifiers => Some(("exprate", 200)),
        Case::ForgeDoubleLoot | Case::ForgeBoostedExhaustedDoubleLoot => Some(("lootrate", 200)),
        Case::ForgeReducedLoot => Some(("lootrate", 1)),
        _ => None,
    };
    let _event_clock = event_rate
        .map(|(kind, rate)| {
            use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};

            let schedule = Schedule::parse(&format!(
                r#"{{"events":[{{"name":"party-xp-test","startdate":"01/01/2030",
                    "enddate":"01/02/2030","ingame":{{"{kind}":{rate}}}}}]}}"#
            ))
            .map_err(debug)?;
            Ok::<_, String>(test_clock::set(schedule, 1_893_456_000))
        })
        .transpose()?;
    let bewitched = match case {
        Case::BewitchedSuccess | Case::BewitchedMissedRound => {
            use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
            let rule = oteryn_gameplay_world_change::rounds::bewitched()?;
            let starts_at: i64 = sqlx::query_scalar(
                "SELECT extract(epoch FROM (make_date(2026,$1,$2)+time '10:00') AT TIME ZONE 'Europe/Berlin')::bigint",
            ).bind(rule.start_month).bind(rule.start_day).fetch_one(&h.pool).await?;
            let schedule = Schedule::parse(r#"{"events":[]}"#).map_err(debug)?;
            Some((rule, starts_at, test_clock::set(schedule, rule.end(starts_at))))
        }
        _ => None,
    };
    let bewitched_success = matches!(case, Case::BewitchedSuccess);
    let listed_end = match case {
        Case::SharedListed | Case::ModifiersListed => Some(listed::End::LostAnswer),
        Case::SharedLostListed => Some(listed::End::Crashed),
        Case::SharedLeftListed => Some(listed::End::Left),
        _ => None,
    };
    let case = match case {
        Case::BewitchedSuccess | Case::BewitchedMissedRound => Case::Shared,
        Case::EventModifiers | Case::ModifiersListed => Case::Modifiers,
        Case::ForgeDoubleLoot
        | Case::ForgeReducedLoot
        | Case::ForgeBoostedExhausted
        | Case::ForgeBoostedExhaustedDoubleLoot
        | Case::ForgeDuplexRetry => Case::ForgeReplay,
        Case::T94
        | Case::DoubleExperience
        | Case::SharedListed
        | Case::SharedLostListed
        | Case::SharedLeftListed => Case::Shared,
        Case::CharmCarnage
        | Case::TaskBoardParty
        | Case::TaskBoardUnbound
        | Case::TaskBoardPrechange
        | Case::TaskBoardOrdered
        | Case::CorpseFree => Case::OneHit,
        Case::TaskBoardForeign => Case::Foreign,
        Case::TaskBoardTalisman
        | Case::CharmIncoming
        | Case::CharmNumb
        | Case::CharmCleanse
        | Case::CharmCripple
        | Case::CharmFatalHold
        | Case::CharmMana
        | Case::CharmBless
        | Case::CharmParry => Case::Offence,
        other => other,
    };
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let first =
        crate::world_party_runtime_postgres_cases::committed_fresh_player(h, 60, 62, 70, now)
            .await?;
    let second =
        crate::world_party_runtime_postgres_cases::committed_fresh_player(h, 61, 63, 71, now)
            .await?;
    let third = if matches!(case, Case::Foreign | Case::ForgeForeign) {
        Some(
            crate::world_party_runtime_postgres_cases::committed_fresh_player(h, 62, 64, 72, now)
                .await?,
        )
    } else {
        None
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let recovery = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let channel = ChannelId::decode(&id(CHANNEL)).map_err(debug)?;
    let active = controller.active().expect("active");
    let native = active.native_gameplay().expect("native");
    let room = pin.qualified_room().clone();
    let position = MovementLocalPosition {
        x: 2,
        y: 11,
        floor: -7,
    };
    let pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        room.map_revision_digest(),
        (position.x, position.y, position.floor),
    );
    sqlx::query("INSERT INTO game_control_scope_grants(control_role,world_id,channel_id,operation) VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,NULL,$4,$5,$6)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).bind(pin.activation_sequence().to_string())
        .bind(pin.server_artifact_digest().as_slice()).bind(pin.client_artifact_digest().as_slice()).bind(pin.frame_binding_digest().as_slice())
        .execute(&h.pool).await?;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        h.node.fact().node_id(),
        h.node.fact().registration_revision(),
        1,
        1,
        "runtime-scope-assignment:1",
        5,
        pin.clone(),
    )
    .map_err(debug)?;
    if matches!(task_board_case, Case::CharmFatalHold) {
        // Keep the rat ordinary: the hold outlasts a Forge population tick, and a Forge
        // classification restores full health.
        let policies = native
            .policies()
            .policies()
            .iter()
            .map(|policy| {
                let mut policy = policy.as_ref().clone();
                if policy.definition_key == "oteryn:creature.rat" {
                    policy.forge_difficulty = None;
                }
                policy
            })
            .collect();
        runtime
            .install_companion_policies(
                crate::content::creature_policy::CompiledCreaturePolicies::from_active_artifact(
                    native.policies().source_digest(),
                    policies,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
    } else {
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
    }
    if forge_boosted_exhausted {
        runtime.install_daily_boost(crate::content::daily_boost::DailyBoostSelection {
            reset_epoch: 1,
            creature: "oteryn:creature.rat".into(),
            boss: "oteryn:creature.ferumbras".into(),
        }).map_err(debug)?;
    }
    // Explicit qualification placement through the normal activation owner. Policies and
    // health come from the active artifact; distinct sources permit two pending deaths.
    let mut sources = Vec::new();
    // Thalom (1,10,-7) is a protection-zone stair; (2,12,-7) is an open combat cell.
    for (key, x, y) in [
        ("oteryn:creature.rat", 1, 11),
        ("oteryn:creature.cave_rat", 1, 12),
        ("oteryn:creature.rat", 2, 12),
    ] {
        if x == 2 && !matches!(task_board_case, Case::TaskBoardOrdered) {
            continue;
        }
        let key = if matches!(case, Case::EngencHits) {
            "oteryn:creature.party_skeleton"
        } else if cake_case {
            "oteryn:creature.cave_rat"
        } else if matches!(task_board_case, Case::TaskBoardOrdered) {
            "oteryn:creature.rat"
        } else {
            key
        };
        if y == 12
            && !matches!(
                case,
                Case::Concurrent | Case::OneHit | Case::PartyLootShared | Case::PartyLootRetry | Case::Eqmod2 | Case::CharmSecondary
            )
            && !matches!(task_board_case, Case::TaskBoardTalisman)
        {
            continue;
        }
        let policy = runtime.companion_policy(key).map_err(debug)?;
        sources.push((
            vec![(x, y, -7)],
            60_000,
            5_000,
            key.to_owned(),
            u64::try_from(policy.maximum_health)?,
        ));
    }
    if matches!(case, Case::ForgeSliver) {
        super::forge_creature_fixtures::select_nominal_sliver_miss(&mut runtime, native.reward_table())?;
    }
    if matches!(case, Case::ForgeReplay) {
        super::forge_creature_fixtures::select_distinct_dust_draws(
            &mut runtime,
            [&first, &second]
                .map(|player| *player.current_character_lease().character_id().as_bytes()),
        )?;
    }
    runtime.realize_activation_spawns(sources).map_err(debug)?;
    for creature in runtime.visible_entities().creatures {
        let snapshot = runtime.companion_snapshot(creature.actor).map_err(debug)?;
        assert_eq!(snapshot.forge, None, "activation admits ordinary creatures");
        assert_eq!(
            snapshot.maximum_health,
            snapshot.state.policy.maximum_health
        );
    }
    if case.forge() {
        // Forge selection is timed owner work, never a side effect of realizing a spawn.
        runtime
            .drive_spawn_respawns(10_000_000, |_, _| false)
            .map_err(debug)?;
    }
    let mut players = Vec::new();
    let mut currents = vec![&first, &second];
    if let Some(third) = &third {
        currents.push(third);
    }
    for current in currents {
        let session = current.current_game_session_id();
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(current.current_character_lease().character_id().as_bytes().as_slice()).execute(&h.pool).await?;
        players.push((actor, session));
    }
    // PARTY-1 remains the sole writer: invite, accept and leader toggle use its real receipts.
    let lane = crate::durability::spell_owner_commit::SpellLane::new(world, channel);
    let permit = lane.acquire().await.map_err(|_| "lane")?;
    let mut party = None;
    for (index, number, action) in [
        (
            0,
            1,
            PartyAction::Invite {
                target: *second.current_character_lease().character_id().as_bytes(),
            },
        ),
        (1, 1, PartyAction::Leave),
        (0, 2, PartyAction::SetSharedExperience { enabled: true }),
    ] {
        let current = if index == 0 { &first } else { &second };
        let item_fence = crate::durability::item_transfer::CurrentCharacterItemFence {
            character_id: crate::domain::CharacterId::from_bytes(
                *current.current_character_lease().character_id().as_bytes(),
            )
            .map_err(debug)?,
            game_session_id: current.current_game_session_id(),
            connection_generation: current.current_connection_generation(),
            character_lease_generation: current.current_character_lease().generation(),
            runtime_scope: current.current_runtime_scope(),
            scope_ownership_generation: current.current_scope_generation(),
        };
        let mut tx = h.pool.begin().await?;
        let authority =
            crate::durability::spell_item_transaction::assert_spell_item_authority_in_transaction(
                &mut tx,
                &permit,
                &h.root,
                &recovery,
                &h.node,
                &item_fence,
                CommandRef::new(
                    current.current_game_session_id(),
                    CommandId::new(number).map_err(debug)?,
                ),
                [1; 32],
            )
            .await
            .map_err(debug)?;
        let action = if index == 1 {
            PartyAction::Accept {
                party: party.ok_or("party")?,
            }
        } else {
            action
        };
        let visible = if matches!(action, PartyAction::Invite { .. }) {
            crate::durability::admission_journal::party_target_binding::prove_visible_party_target_in_transaction(&mut tx,&h.root,&authority,&runtime,
                players[0].0,players[1].0,players[1].1).await.map_err(debug)?
        } else {
            None
        };
        let receipt = crate::durability::world_party::apply_world_party_command_in_transaction(
            &mut tx,
            &authority,
            action,
            visible.as_ref(),
        )
        .await
        .map_err(debug)?;
        assert_eq!(receipt.disposition, "APPLIED");
        party = receipt.party_id;
        tx.commit().await?;
    }
    drop(permit);
    let creature = runtime
        .visible_entities()
        .creatures
        .first()
        .copied()
        .expect("rat");
    let rat = oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
        identity: creature.actor.placement_identity(),
        generation: creature.generation,
    };
    let door_content = crate::world_runtime::ReferenceContentGeneration::from_content(room.door())
        .map_err(debug)?;
    let door_fence = crate::world_runtime::ScopeContentGenerationFence::for_test(
        first.current_runtime_scope(),
        first.current_scope_generation(),
        door_content,
    );
    let door = Mutex::new(
        crate::world_runtime::bind_native_entry_door(
            room.door(),
            &door_fence,
            first.current_runtime_scope(),
            first.current_scope_generation(),
        )
        .map_err(debug)?,
    );
    let descriptor=crate::native_admission_source::descriptor::ProducerDescriptor::new("platform-test".into(),("127.0.0.1".into(),1),"source.test".into(),"source.test".into(),
        vec![rustls::pki_types::CertificateDer::from(include_bytes!("../../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/ca.der").to_vec())],
        vec![rustls::pki_types::CertificateDer::from(include_bytes!("../../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client.der").to_vec())],
        rustls::pki_types::PrivateKeyDer::try_from(include_bytes!("../../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client-key.der").to_vec())?).map_err(debug)?;
    let evidence = crate::gameplay_transport::fresh_evidence::FreshEvidenceSource::new(descriptor);
    let spells = native.spell_book();
    let achievements =
        crate::achievement_catalogue::AchievementCatalogue::embedded().map_err(debug)?;
    let charms =
        crate::content::charm_source::CanonicalCharmCatalogue::embedded().map_err(debug)?;
    let runtime = Mutex::new(runtime);
    let mut owner = crate::gameplay_transport::composed_test_owner::ComposedTestOwner {
        root: &h.root,
        character: &recovery,
        holder: &h.node,
        evidence: &evidence,
        world_id: world,
        channel_id: channel,
        required_capabilities:
            crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
                &[],
                first.current_runtime_scope(),
                1,
                "policy-1",
                crate::gameplay_transport::world_required_capabilities::offered_for_scope(false, None),
            )
            .map_err(debug)?,
        runtime: &runtime,
        door: &door,
        spells,
        achievements: &achievements,
        imported_charms: &charms,
        room: &room,
    }
    .build();
    owner.active_generation = Some(active);
    owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&room));
    owner.clock_origin = std::time::Instant::now()
        .checked_sub(Duration::from_secs(60))
        .expect("clock");
    for (index, (actor, session)) in players.iter().copied().enumerate() {
        let (observed, _) =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(session)
                .await
                .map_err(|e| format!("party XP current session: {e:?}"))?;
        let character = crate::domain::CharacterId::from_bytes(
            *observed.current_character_lease().character_id().as_bytes(),
        )
        .map_err(debug)?;
        h.root
            .read_current_character(&recovery, character)
            .await
            .map_err(|e| format!("party XP current root: {e:?}"))?;
        owner
            .admit_progression_session(&mut AdmittedSession {
                game_session_id: session,
                world_id: world,
                channel_id: channel,
                runtime_actor: Some(actor),
                first_entry: FirstEntryOutcome::NotApplicable,
                controller: None,
                continuity: SessionContinuity::FRESH,
                item_fence: None,
            })
            .await;
        let (facts, build) = initialize_build(
            &owner,
            session,
            // PZ settlement needs two nonzero damage XP shares. A knight beside a
            // monk can deal too little of the 20-HP rat to earn one base XP.
            if index == 0 || matches!(case, Case::Modifiers | Case::Pz) {
                "monk"
            } else {
                "knight"
            },
            90 + index as u8,
        )
        .await?;
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(&runtime, actor, session, facts, (0, 0), owner.owner_now())
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &build));
        if forge_boosted_exhausted {
            states.load_stamina(&runtime, actor, session, 840);
            assert_eq!(states.live_stamina(actor, session), Some(840));
        }
    }
    for (actor, session) in &players {
        assert!(owner.refresh_source_party_presence(*actor, *session).await);
    }
    let loot_peer = if case.party_loot() {
        use crate::gameplay_transport::connection::FreshAdmissionAuthority;
        let (actor, session) = players[1];
        let mut admitted = AdmittedSession {
            game_session_id: session,
            world_id: world,
            channel_id: channel,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::NotApplicable,
            controller: None,
            continuity: SessionContinuity::FRESH,
            item_fence: None,
        };
        let mut loot_capabilities = vec![92, oteryn_protocol_oteryn::zones_nologout::CAPABILITY_PARTY_LOOT_NOTICE_V1];
        if !matches!(case, Case::PartyLootLock) {
            loot_capabilities.insert(0, 10);
        }
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                crate::gameplay_transport::capabilities::PRODUCTION_OFFERED_CAPABILITIES,
                &loot_capabilities,
            )
            .ok_or("loot peer capability selection")?;
        assert!(owner.server_messages_joined(admitted));
        if admitted.continuity.selected_capabilities.contains(10) {
            assert_eq!(owner.analyser_snapshot(admitted).await, Some(false));
        }
        Some(admitted)
    } else {
        None
    };

    if matches!(
        task_board_case,
        Case::TaskBoardParty
            | Case::TaskBoardForeign
            | Case::TaskBoardTalisman
            | Case::TaskBoardUnbound
            | Case::TaskBoardPrechange
            | Case::TaskBoardOrdered
            | Case::CorpseFree
            | Case::ForgeDuplexRetry
    ) {
        task_board::install_boards(&mut owner, h, &players, &pin).await?;
    }
    if matches!(case, Case::EliteNoShared) {
        task_board::install_boards(&mut owner, h, &players, &pin).await?;
        task_board::install_elite_last_kill(&owner, h, &players).await?;
    }
    if matches!(task_board_case, Case::TaskBoardPrechange) {
        task_board::prepare_selection(&owner, h, players[1].1).await?;
    }
    if matches!(task_board_case, Case::TaskBoardTalisman) {
        return task_board::qualify_talisman(&mut owner, h, &players).await;
    }
    if matches!(case, Case::SoulWarTerminal) {
        return super::soul_war_fixtures::terminal_expiry_case(&owner, &h.pool, &players).await;
    }
    if matches!(case, Case::Stamina | Case::ClientStamina) {
        return super::hunting_stamina_fixtures::qualify(
            &mut owner, h, &players, matches!(case, Case::ClientStamina),
        ).await;
    }
    if matches!(case, Case::CharmSecondary) {
        return super::all_charms_secondary_fixtures::qualify(&mut owner, h, &players).await;
    }
    if matches!(case, Case::CriticalHit | Case::FatalHit | Case::PerfectShot) {
        return super::hit_modifier_presentation_fixtures::qualify(&owner, h, players[0], creature.actor, rat, case).await;
    }
    if matches!(case, Case::Eqmod2) {
        return super::equipment_mods_fixtures::qualify(&mut owner, h, &players).await;
    }
    if matches!(case, Case::EngencHits) {
        return super::engenc_ordinary_hits_fixtures::qualify(&mut owner, h, &players).await;
    }
    if matches!(task_board_case, Case::CharmBless) {
        return super::srx2_charm_consumers_fixtures::bless(&mut owner, h, &players).await;
    }
    if matches!(task_board_case, Case::CharmMana) {
        return super::srx2_charm_consumers_fixtures::mana(&mut owner, &players).await;
    }
    if matches!(task_board_case, Case::CharmCripple | Case::CharmFatalHold) {
        return super::srx2_charm_consumers_fixtures::control(
            &mut owner,
            &players,
            if matches!(task_board_case, Case::CharmCripple) {
                "cripple"
            } else {
                "fatal_hold"
            },
        )
        .await;
    }
    if matches!(task_board_case, Case::CharmParry) {
        return super::srx2_charm_consumers_fixtures::incoming(&mut owner, &players, "parry").await;
    }
    if matches!(task_board_case, Case::CharmNumb) {
        return super::srx2_charm_consumers_fixtures::incoming(&mut owner, &players, "numb").await;
    }
    if matches!(task_board_case, Case::CharmCleanse) {
        return super::srx2_charm_consumers_fixtures::incoming(&mut owner, &players, "cleanse").await;
    }
    if matches!(task_board_case, Case::CharmIncoming) {
        return super::srx2_charm_consumers_fixtures::incoming(&mut owner, &players, "adrenaline_burst")
            .await;
    }
    if matches!(task_board_case, Case::CharmCarnage) {
        return super::srx2_charm_consumers_fixtures::carnage(&mut owner, h, &players).await;
    }
    if matches!(case, Case::Offence) {
        return super::equipped_offence_fixtures::qualify(&owner, h, &players).await;
    }
    let shared_xp = !case.party_loot()
        || matches!(case, Case::PartyLootShared | Case::PartyLootRetry | Case::PartyLootInactive | Case::PartyLootModeChanged);
    owner
        .states
        .chat
        .admit(players[0].1, "Party Leader", owner.owner_now());
    owner
        .states
        .chat
        .admit(players[1].1, "Party Member", owner.owner_now());
    for (index, command_id, text, expected) in [
        (
            0,
            3,
            "/sharedxp off",
            oteryn_protocol_oteryn::chat::ChatDisposition::Ok,
        ),
        (
            1,
            2,
            "/sharedxp on",
            oteryn_protocol_oteryn::chat::ChatDisposition::Rejected,
        ),
        (
            0,
            4,
            if shared_xp { "/sharedxp on" } else { "/sharedxp off" },
            oteryn_protocol_oteryn::chat::ChatDisposition::Ok,
        ),
    ] {
        let (actor, session) = players[index];
        let toggle = crate::gameplay_transport::connection::FreshAdmissionAuthority::chat_intent(
            &owner,
            actor,
            session,
            command_id,
            oteryn_protocol_oteryn::chat::ChatIntent::Say {
                mode: oteryn_protocol_oteryn::chat::ChatSpeechMode::Say,
                text: text.into(),
            },
        );
        let result = if command_id == 4 && matches!(case, Case::Shared) {
            let reference = crate::foundation::CommandRef::new(
                session,
                crate::foundation::CommandId::new(command_id).map_err(debug)?,
            );
            let (result, lost) = crate::durability::with_store_commit_ack_loss(
                crate::durability::observe_store_command_commit(reference, |_| {}, toggle),
            )
            .await;
            assert!(
                lost,
                "the shared-XP command committed before losing its reply"
            );
            let runtime = owner.runtime.lock().await;
            let party = runtime
                .cached_world_party(actor, session)
                .map_err(debug)?
                .ok_or("shared-XP party projection")?;
            assert!(party.shared_xp_enabled);
            result
        } else {
            toggle.await
        };
        assert_eq!(result.disposition, expected);
        let enabled: bool = sqlx::query_scalar("SELECT shared_xp_enabled FROM game_parties")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(enabled, command_id == 4 && shared_xp);
    }
    assert_eq!(owner.states.chat.drain(players[0].1).len(), 2);
    assert_eq!(owner.states.chat.drain(players[1].1).len(), 1);
    let party_spell = (1..=u32::try_from(spells.source_len())?)
        .filter_map(std::num::NonZeroU32::new)
        .find(|index| {
            spells.source_indexed(*index).is_some_and(|(spell, _)| {
                matches!(spell.execution, crate::spell::Execution::PartyBuff(_))
            })
        })
        .ok_or("production party spell")?;
    let feedback = owner
        .cast_spell_dispatch(
            players[0].0,
            players[0].1,
            20,
            crate::gameplay_transport::actor_spell::SpellCastIntent {
                spell: party_spell,
                target: oteryn_protocol_oteryn::actor_spell::SpellTarget::None,
                aim_at_target: false,
            },
        )
        .await
        .ok_or("party cast completed")?;
    assert_ne!(
        feedback.disposition,
        oteryn_protocol_oteryn::actor_spell::SpellCastDisposition::Cast,
        "unbuilt/unentitled fixture cannot cast"
    );
    assert!(
        matches!(owner.states.chat.next(players[0].1),Some(oteryn_protocol_oteryn::chat::ChatLine::Private{speaker_name,text})
        if speaker_name=="Game" && text.starts_with("Party spell"))
    );
    if matches!(task_board_case, Case::TaskBoardOrdered) {
        return task_board::qualify_ordered_deaths(&mut owner, h, &players).await;
    }
    if case.forge() {
        super::forge_creature_fixtures::prepare(&owner, h, &players, case).await?;
    }
    if matches!(case, Case::Shared) {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
            .execute(&mut *tx)
            .await?;
        let denied=sqlx::query("UPDATE game_character_build_state SET stamina_minutes=0 WHERE character_id=encode($1,'hex')::uuid")
            .bind(first.current_character_lease().character_id().as_bytes().as_slice()).execute(&mut *tx).await.expect_err("XP consumer cannot assign stamina");
        assert_eq!(
            denied.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("42501")
        );
        tx.rollback().await?;
    }
    let first_id = first.current_character_lease().character_id();
    let second_id = second.current_character_lease().character_id();
    if cake_case {
        sqlx::query(
            "INSERT INTO game_cake_world_progress(world_id,event_year)
             VALUES(encode($1,'hex')::uuid,2026)",
        )
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
        sqlx::query(
            "INSERT INTO game_cake_phases(world_id,event_year,stage,layer,bonus_activated_at,bonus_until)
             SELECT encode($1,'hex')::uuid,2026,3,4,activated,activated+interval '604800 seconds'
             FROM (SELECT CASE WHEN $3 THEN NULL
                 WHEN $2 THEN statement_timestamp() - interval '1 second'
                 ELSE statement_timestamp() - interval '604801 seconds' END AS activated) sample",
        )
        .bind(world.as_bytes().as_slice())
        .bind(cake_xp_active)
        .bind(cake_kill_before_activation)
        .execute(&h.pool)
        .await?;
        let (actor, session) = players[0];
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        states
            .get_mut(&runtime, actor, session)
            .ok_or("cake player")?
            .apply_owner_premium_transition(true, Some(u64::MAX))
            .map_err(debug)?;
    }
    // A queued death takes its time from the scheduled-event clock. The Cake window is wall
    // time, so this clock leaves the neutral epoch once the window row exists.
    let _cake_clock = if cake_case {
        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                .fetch_one(&h.pool)
                .await?;
        Some(test_clock::set(Schedule::default(), now))
    } else {
        None
    };
    if let Some((rule, starts_at, _clock)) = &bewitched {
        let completed = i32::from(rule.rounds()) - i32::from(!bewitched_success);
        sqlx::query(
            "INSERT INTO game_world_event_rounds
             SELECT encode($1,'hex')::uuid,$2,$3,round_index,$4
             FROM generate_series(0,$5 - 1) AS round_index
             UNION ALL
             SELECT encode($6,'hex')::uuid,$2,$3,round_index,$4
             FROM generate_series(0,$7 - 1) AS round_index",
        )
        .bind(world.as_bytes().as_slice())
        .bind(&rule.key)
        .bind(starts_at)
        .bind(rule.goal)
        .bind(completed)
        .bind(id(89).as_slice())
        .bind(i32::from(rule.rounds()))
        .execute(&h.pool)
        .await?;
    }
    if t94_case {
        t94::prepare(h, &recovery, world, first_id, second_id).await?;
    }
    if event_modifiers {
        sqlx::query("INSERT INTO game_character_store_xp_boosts(operation_id,character_id,world_id,starts_at,expires_at,percent) VALUES(game_character_uuid_v7(),encode($1,'hex')::uuid,encode($2,'hex')::uuid,game_daily_effect_now(),game_daily_effect_now()+interval '5 minutes',50)")
            .bind(second_id.as_bytes().as_slice()).bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
    }
    if matches!(case, Case::Modifiers) {
        for (index, kind) in [(0, 1_u8), (1, 3_u8)] {
            let (actor, session) = players[index];
            let fence = crate::gameplay_transport::character_gameplay_fence::current(
                &owner, session, false,
            )
            .await
            .ok_or("prey fence")?;
            // Start with a valid retained selection, then activate through the production command.
            sqlx::query("INSERT INTO game_character_prey_slots(character_id,slot,state,creature_list,hunting_s_left,slot_epoch) VALUES(encode($1,'hex')::uuid,1,'SELECTION',ARRAY['oteryn:creature.rat'],0,1)").bind(fence.character_id.as_bytes().as_slice()).execute(&h.pool).await?;
            let occurrence = crate::gameplay_transport::npc_trade_command::derived(
                b"prey:command:v1",
                session,
                900,
            );
            // Reproducible fixture entropy chooses grade 10 and this consumer's type.
            use sha2::{Digest, Sha256};
            let secret = (0..4096_u32)
                .map(|n| Sha256::digest(n.to_be_bytes()).to_vec())
                .find(|secret| {
                    let value = |ordinal: u64| {
                        let hash = Sha256::digest(
                            [
                                secret.as_slice(),
                                occurrence.as_slice(),
                                b"oteryn.prey.bonus.v1",
                                &ordinal.to_be_bytes(),
                            ]
                            .concat(),
                        );
                        u64::from_be_bytes(hash[..8].try_into().expect("hash"))
                    };
                    value(0) % 4 == u64::from(kind - 1) && value(1) % 10 == 9
                })
                .ok_or("prey entropy")?;
            sqlx::query("UPDATE game_prey_decision_root SET secret=$1")
                .bind(secret)
                .execute(&h.pool)
                .await?;
            let mut admitted = AdmittedSession {
                game_session_id: session,
                world_id: owner.world_id,
                channel_id: owner.channel_id,
                runtime_actor: Some(actor),
                first_entry: FirstEntryOutcome::Positioned,
                controller: None,
                continuity: SessionContinuity::FRESH,
                item_fence: Some(fence.item_fence()),
            };
            admitted.continuity.selected_capabilities=crate::gameplay_transport::capabilities::SelectedCapabilities::select(&crate::gameplay_transport::prey::offered(crate::gameplay_transport::connection::FreshAdmissionAuthority::offered_capabilities(&owner),true),&[6,140]).ok_or("prey selection")?;
            let bytes = oteryn_protocol_oteryn::prey::encode_request(
                &oteryn_protocol_oteryn::prey::Request::Select { slot: 1, index: 1 },
            )
            .map_err(debug)?;
            let crate::gameplay_transport::guild_intent::GuildReply::Payload(bytes) =
                owner.prey_wire(admitted, 900, &bytes).await
            else {
                return Err("prey selection refused".into());
            };
            let reply = oteryn_protocol_oteryn::prey::decode_reply(&bytes).map_err(debug)?;
            assert_eq!((reply.slots[0].bonus, reply.slots[0].grade), (kind, 10));
            let runtime = owner.runtime.lock().await;
            assert_eq!(
                owner.states.spell_states.lock().await.prey_percent(
                    &runtime,
                    actor,
                    session,
                    "oteryn:creature.rat",
                    kind,
                    owner.owner_now().get(),
                ),
                if kind == 1 { 25 } else { 40 }
            );
        }
        sqlx::query("UPDATE game_character_build_state SET stamina_minutes=840 WHERE character_id=encode($1,'hex')::uuid")
            .bind(second_id.as_bytes().as_slice()).execute(&h.pool).await?;
    }
    if matches!(case, Case::Exhausted) {
        sqlx::query("UPDATE game_character_build_state SET stamina_minutes=0 WHERE character_id=encode($1,'hex')::uuid")
            .bind(second_id.as_bytes().as_slice()).execute(&h.pool).await?;
    }
    if matches!(case, Case::Pz) {
        let fence = owner
            .current_quest_fence(players[0].1)
            .await
            .map_err(|_| "PZ fence")?
            .ok_or("PZ fence")?;
        h.root
            .write_ahead_pvp_deadlines(
                &recovery,
                &h.node,
                fence,
                vec![crate::durability::pvp_state::PvpWriteAhead {
                    character_id: fence.character_id,
                    kinds: crate::durability::pvp_state::PvpDeadlineKinds {
                        pz_block: true,
                        ..Default::default()
                    },
                }],
            )
            .await
            .map_err(debug)?;
    }
    let foreign_case = matches!(case, Case::Foreign | Case::ForgeForeign);
    let staged_ally = case.staged_ally() || matches!(case, Case::ForgeForeign);
    let staged_contributors: &[usize] = match case {
        Case::Foreign => &[2, 0],
        Case::ForgeForeign => &[2, 1],
        Case::Pz | Case::Concurrent => &[0],
        _ if case.staged_ally() => &[1],
        _ => &[],
    };
    // Bank comparable damage on both sides so each earns XP from the ordinary rat.
    // Two hits at the upper bound still leave it alive. Forge needs a recent hit
    // from the outside contributor and the party member before the leader kills.
    let foreign_hit = 4..=9;
    // The PZ leader earns XP from five damage and leaves the ally at least as much:
    // the rat has 20 health and no defence to soften the leader's swing. The monk ally of
    // the modifier cases needs the same bound: its content-seeded swing can kill the rat.
    let earning_hit = 5..=9;
    let finishing_health = if matches!(case, Case::ForgeForeign) {
        // Keep the leader the top damager even though the other two swing first.
        foreign_hit.end() + 1
    } else {
        1
    };
    for &index in staged_contributors {
        let (actor, session) = players[index];
        {
            let runtime = owner.runtime.lock().await;
            if case.forge() {
                assert!(owner.states.attack.lock().await.set_modes(
                    &runtime,
                    actor,
                    session,
                    oteryn_protocol_oteryn::attack::FightModes {
                        fight_mode: oteryn_protocol_oteryn::attack::FightMode::Offensive,
                        ..oteryn_protocol_oteryn::attack::FightModes::DEFAULT
                    }
                ));
            }
            let command = if foreign_case || matches!(case, Case::Pz | Case::Modifiers) {
                let staged_hit = if foreign_case {
                    &foreign_hit
                } else {
                    &earning_hit
                };
                let states = owner.states.spell_states.lock().await;
                let state = states
                    .get(&runtime, actor, session)
                    .ok_or("staged attacker")?;
                let damage = fixture_fist_damage(
                    &runtime,
                    (actor, session),
                    state,
                    creature.actor,
                    owner.owner_now(),
                )?;
                (1..1000)
                    .find(|&command| {
                        damage(command).is_some_and(|(blocked, unblocked)| {
                            staged_hit.contains(&blocked) && staged_hit.contains(&unblocked)
                        })
                    })
                    .ok_or("bounded contributor swing")?
            } else {
                30
            };
            assert_eq!(
                owner.states.attack.lock().await.set_target(
                    &runtime,
                    Some(&room),
                    actor,
                    session,
                    owner.owner_now(),
                    Some(rat),
                    command
                ),
                oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok
            );
        }
        let initial_health = {
            let runtime = owner.runtime.lock().await;
            runtime
                .companion_snapshot(creature.actor)
                .map_err(debug)?
                .health
        };
        for pass in 0..REAL_SWING_PASSES {
            owner.refresh_attack_weapon(actor, session).await;
            owner.drain_auto_attacks().await;
            let runtime = owner.runtime.lock().await;
            let health = runtime
                .visible_entities()
                .creatures
                .iter()
                .find(|c| c.actor.placement_identity() == rat.identity)
                .and_then(|c| runtime.companion_snapshot(c.actor).ok())
                .ok_or("living rat")?
                .health;
            let contributed = if foreign_case {
                let damage = initial_health - health;
                assert!(foreign_hit.contains(&damage), "staged damage: {damage}");
                true
            } else if index == 0 && matches!(case, Case::Concurrent) {
                health < initial_health
            } else {
                initial_health - health >= 5
            };
            if contributed {
                owner.states.attack.lock().await.set_target(
                    &runtime,
                    Some(&room),
                    actor,
                    session,
                    owner.owner_now(),
                    None,
                    31,
                );
                break;
            }
            assert!(pass + 1 < REAL_SWING_PASSES, "initial contributor hit");
            drop(runtime);
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(Duration::from_secs(3))
                .expect("clock");
        }
    }
    let foreign_staged = if matches!(case, Case::Foreign) {
        // The foreign and leader shares came from real swings. Leave one HP so the
        // member's first landed swing kills while the leader's activity is recent.
        // Lab damage has no character and does not enter reward_damage_shares.
        let foreign = third
            .as_ref()
            .ok_or("third character")?
            .current_character_lease()
            .character_id();
        let mut runtime = owner.runtime.lock().await;
        let health = runtime
            .companion_snapshot(creature.actor)
            .map_err(debug)?
            .health;
        runtime
            .commit_monster_lab_damage(creature.actor, b"party-xp-foreign-fixture", health - 1)
            .map_err(debug)?;
        // The real damage the kill will settle, before the member's lethal hit.
        let shares = runtime
            .borrow_combat_death()
            .reward_damage_shares(creature.actor)
            .map_err(debug)?;
        let dealt = |character: &[u8]| {
            shares
                .iter()
                .filter(|share| share.character.as_bytes()[..] == *character)
                .map(|share| share.total)
                .sum::<u64>()
        };
        let staged = (
            dealt(&first_id.as_bytes()[..]),
            dealt(&foreign.as_bytes()[..]),
        );
        assert_eq!(shares.len(), 2, "only the leader and the foreign Character");
        assert!(staged.0 > 0 && staged.1 > 0, "staged damage {staged:?}");
        Some(staged)
    } else {
        None
    };
    if matches!(case, Case::Concurrent) {
        // The leader's real swings qualify activity. Leave one HP so the member's
        // first landed swing kills before content-seeded misses make that activity stale.
        // Lab damage has no character and does not enter reward_damage_shares.
        let mut runtime = owner.runtime.lock().await;
        let health = runtime
            .companion_snapshot(creature.actor)
            .map_err(debug)?
            .health;
        runtime
            .commit_monster_lab_damage(creature.actor, b"party-xp-concurrent-fixture", health - 1)
            .map_err(debug)?;
    }
    if staged_ally {
        // Leave a lethal swing for the leader inside the ally's activity window.
        let mut runtime = owner.runtime.lock().await;
        let health = runtime
            .companion_snapshot(creature.actor)
            .map_err(debug)?
            .health;
        runtime
            .commit_monster_lab_damage(
                creature.actor,
                b"party-xp-staged-ally-fixture",
                health - finishing_health,
            )
            .map_err(debug)?;
    }
    if matches!(case, Case::OneHit | Case::PartyLootShared | Case::PartyLootRetry) {
        // The ally earns real activity first; the killer's first hit is lethal.
        let (actor, session) = players[1];
        let target_actor = {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .commit_monster_lab_damage(creature.actor, b"party-xp-one-hit-fixture", 19)
                .map_err(debug)?;
            runtime
                .visible_entities()
                .creatures
                .iter()
                .find(|c| c.actor != creature.actor)
                .map(|c| c.actor)
                .ok_or("activity creature")?
        };
        {
            let runtime = owner.runtime.lock().await;
            let visible = runtime.visible_entities();
            let row = visible
                .creatures
                .iter()
                .find(|c| c.actor == target_actor)
                .ok_or("activity target")?;
            let target = oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
                identity: target_actor.placement_identity(),
                generation: row.generation,
            };
            assert_eq!(
                owner.states.attack.lock().await.set_target(
                    &runtime,
                    Some(&room),
                    actor,
                    session,
                    owner.owner_now(),
                    Some(target),
                    30
                ),
                oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok
            );
        }
        for pass in 0..REAL_SWING_PASSES {
            owner.refresh_attack_weapon(actor, session).await;
            owner.drain_auto_attacks().await;
            let runtime = owner.runtime.lock().await;
            let state = runtime.companion_snapshot(target_actor).map_err(debug)?;
            if state.health < state.maximum_health {
                owner.states.attack.lock().await.set_target(
                    &runtime,
                    Some(&room),
                    actor,
                    session,
                    owner.owner_now(),
                    None,
                    31,
                );
                break;
            }
            assert!(
                pass + 1 < REAL_SWING_PASSES,
                "ally earned committed activity"
            );
            drop(runtime);
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(Duration::from_secs(3))
                .expect("clock");
        }
    }
    for (index, (actor, session)) in players.iter().copied().enumerate() {
        if index == 2
            || (index == 0 && matches!(case, Case::Pz | Case::Concurrent | Case::Foreign))
            || (index == 1
                && (staged_ally
                    || matches!(
                        case,
                        Case::Inactive | Case::OneHit | Case::PartyLootShared | Case::PartyLootRetry | Case::PartyLootInactive | Case::ForgeIdle | Case::EliteNoShared
                    )))
        {
            continue;
        }
        let runtime = owner.runtime.lock().await;
        let command = if foreign_case {
            let states = owner.states.spell_states.lock().await;
            let state = states
                .get(&runtime, actor, session)
                .ok_or("finishing attacker")?;
            let damage = fixture_fist_damage(
                &runtime,
                (actor, session),
                state,
                creature.actor,
                owner.owner_now(),
            )?;
            (1..1000)
                .find(|&command| {
                    damage(command).is_some_and(|(blocked, unblocked)| {
                        blocked >= finishing_health && unblocked >= finishing_health
                    })
                })
                .ok_or("finishing swing")?
        } else {
            if case.forge() || matches!(case, Case::Concurrent | Case::Inactive) {
                assert!(owner.states.attack.lock().await.set_modes(
                    &runtime,
                    actor,
                    session,
                    oteryn_protocol_oteryn::attack::FightModes {
                        fight_mode: oteryn_protocol_oteryn::attack::FightMode::Offensive,
                        ..oteryn_protocol_oteryn::attack::FightModes::DEFAULT
                    },
                ));
            }
            30
        };
        assert_eq!(
            owner.states.attack.lock().await.set_target(
                &runtime,
                Some(&room),
                actor,
                session,
                owner.owner_now(),
                Some(rat),
                command
            ),
            oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok
        );
    }
    for pass in 0..REAL_SWING_PASSES {
        for (actor, session) in &players {
            owner.refresh_attack_weapon(*actor, *session).await;
        }
        owner.drain_auto_attacks().await;
        if matches!(case, Case::ForgeFar) && pass == 0 {
            let (actor, session) = players[1];
            let mut runtime = owner.runtime.lock().await;
            let mut snapshot = runtime.read_actor_position(actor).map_err(debug)?;
            for _ in 0..31 {
                let mut next = snapshot.position();
                next.x += 1;
                snapshot = runtime
                    .borrow_movement_position()
                    .commit_cardinal(snapshot, next)
                    .map_err(debug)?;
            }
            owner.states.attack.lock().await.set_target(
                &runtime,
                Some(&room),
                actor,
                session,
                owner.owner_now(),
                None,
                31,
            );
        }
        if players.iter().any(|(_, session)| {
            owner
                .states
                .attack
                .try_lock()
                .is_ok_and(|a| a.kills().has_session(*session))
        }) {
            break;
        }
        if matches!(task_board_case, Case::CorpseFree) {
            let runtime = owner.runtime.lock().await;
            let killed = runtime
                .companion_snapshot_including_dead(creature.actor)
                .is_ok_and(|snapshot| snapshot.health == 0);
            assert!(
                !killed,
                "a real lethal swing on a corpse-free creature must queue settlement"
            );
        }
        assert!(pass + 1 < REAL_SWING_PASSES, "real swings killed the rat");
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(Duration::from_secs(3))
            .expect("clock");
    }
    if matches!(task_board_case, Case::ForgeDuplexRetry) {
        let pending = task_board::capture_pending(&owner, &players).await?;
        return super::forge_creature_fixtures::assert_duplex_expiry_retry(&owner, h, &pending).await;
    }
    if forge_boosted_exhausted {
        for (_, session) in &players {
            assert_eq!(owner.drain_kill_rewards(*session).await, DrainOutcome::Drained);
        }
        let mints: Vec<String> = sqlx::query_scalar(
            "SELECT loot_purpose_key FROM game_item_mint_receipts ORDER BY loot_purpose_key LIMIT 3",
        ).fetch_all(&h.pool).await?;
        assert_eq!(mints, ["CORPSE_MATERIALIZATION", "oteryn:item.tibia.i37109"]);
        super::forge_creature_fixtures::assert_committed_sliver_in_corpse(&h.pool).await?;
        return Ok(());
    }
    if cake_kill_before_activation || cake_kill_before_expiry {
        let died_at_unix_ms = {
            use crate::gameplay_transport::kill_reward::TakeOutcome;
            let attack = owner.states.attack.lock().await;
            let queue = attack.kills();
            let session = players.iter()
                .find_map(|(_, session)| queue.has_session(*session).then_some(*session))
                .ok_or("queued Cake XP death")?;
            let TakeOutcome::Taken(taken) = queue.take(session, 2) else {
                return Err("could not read the queued Cake XP death".into());
            };
            i64::try_from(taken.entry().ok_or("Cake XP death")?.facts.died_at_unix_ms)?
            // Dropping the read reservation requeues the same death for the real drain.
        };
        assert!(died_at_unix_ms > 0);
        let initially_active: bool = sqlx::query_scalar(
            "SELECT game_cake_bonus_at(encode($1,'hex')::uuid,
                                       to_timestamp($2::bigint::double precision / 1000))",
        )
        .bind(world.as_bytes().as_slice())
        .bind(died_at_unix_ms)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(initially_active, cake_xp_active, "window at the queued death");

        // Move the durable window across the drain without waiting a week.
        // Verify that the fixture straddled the actual queued death timestamp.
        let (active_at_kill, active_at_drain): (bool, bool) = sqlx::query_as(
            "UPDATE game_cake_phases p
             SET bonus_activated_at = sample.activated,
                 bonus_until = sample.activated + interval '604800 seconds'
             FROM (SELECT statement_timestamp() - CASE WHEN $2 THEN interval '0 seconds'
                    ELSE interval '604800 seconds' END AS activated) sample
             WHERE p.world_id=encode($1,'hex')::uuid AND p.event_year=2026
             RETURNING bonus_activated_at<=to_timestamp($3::bigint::double precision / 1000)
                       AND to_timestamp($3::bigint::double precision / 1000)<bonus_until,
                       bonus_activated_at<=statement_timestamp()
                       AND statement_timestamp()<bonus_until",
        )
        .bind(world.as_bytes().as_slice())
        .bind(cake_kill_before_activation)
        .bind(died_at_unix_ms)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!((active_at_kill, active_at_drain), (cake_xp_active, !cake_xp_active));
    }
    if matches!(case, Case::Concurrent) {
        let first_principal = {
            let attack = owner.states.attack.lock().await;
            players
                .iter()
                .find(|(_, s)| attack.kills().has_session(*s))
                .map(|(_, s)| *s)
                .ok_or("first queued kill")?
        };
        let (actor, session) = *players
            .iter()
            .find(|(_, s)| *s != first_principal)
            .ok_or("other principal")?;
        let target = {
            let runtime = owner.runtime.lock().await;
            let creature = runtime
                .visible_entities()
                .creatures
                .iter()
                .find(|c| c.actor.placement_identity() != rat.identity)
                .map(|c| c.actor)
                .ok_or("second creature")?;
            let visible = runtime.visible_entities();
            let row = visible
                .creatures
                .iter()
                .find(|c| c.actor == creature)
                .ok_or("second creature")?;
            let target = oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
                identity: creature.placement_identity(),
                generation: row.generation,
            };
            assert_eq!(
                owner.states.attack.lock().await.set_target(
                    &runtime,
                    Some(&room),
                    actor,
                    session,
                    owner.owner_now(),
                    Some(target),
                    40
                ),
                oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok
            );
            target
        };
        let mut other_active = false;
        for pass in 0..REAL_SWING_PASSES {
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(Duration::from_secs(3))
                .expect("clock");
            for (attacker, attacker_session) in &players {
                owner
                    .refresh_attack_weapon(*attacker, *attacker_session)
                    .await;
            }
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
            if !other_active {
                let runtime = owner.runtime.lock().await;
                let snapshot = runtime
                    .visible_entities()
                    .creatures
                    .iter()
                    .find(|c| c.actor.placement_identity() == target.identity)
                    .and_then(|c| runtime.companion_snapshot(c.actor).ok())
                    .ok_or("second creature")?;
                if snapshot.health <= snapshot.maximum_health / 2 {
                    let (other, other_session) = *players
                        .iter()
                        .find(|(_, s)| *s == first_principal)
                        .ok_or("other actor")?;
                    owner.states.attack.lock().await.set_target(
                        &runtime,
                        Some(&room),
                        other,
                        other_session,
                        owner.owner_now(),
                        Some(target),
                        40,
                    );
                    other_active = true;
                }
            }
            assert!(pass + 1 < REAL_SWING_PASSES, "second real kill");
        }
    }
    if matches!(case, Case::Stale | Case::ForgeStale) {
        sqlx::query("UPDATE game_durability_admission_character_guards SET lease_generation=lease_generation+1 WHERE character_id=encode($1,'hex')::uuid")
            .bind(second_id.as_bytes().as_slice()).execute(&h.pool).await?;
        let principal = {
            let attack = owner.states.attack.lock().await;
            players
                .iter()
                .find(|(_, s)| attack.kills().has_session(*s))
                .map(|(_, s)| *s)
                .ok_or("queued kill")?
        };
        assert_eq!(
            owner.drain_kill_rewards(principal).await,
            DrainOutcome::Deferred
        );
        let counts:(i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM game_character_xp_receipts),(SELECT count(*) FROM game_party_kill_xp_receipts)")
            .fetch_one(&h.pool).await?;
        assert_eq!(counts, (0, 0));
        if case.forge() {
            super::forge_creature_fixtures::assert_no_gain(h).await?;
        }
        eprintln!("PARTY-XP-1 POSTGRES_ASSERTIONS_COMPLETED stale_lease_rejected");
        return Ok(());
    }
    if matches!(case, Case::PzContention) {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:party-xp-pz:' || encode($1,'hex'),0))")
            .bind(first_id.as_bytes().as_slice()).execute(&mut *tx).await?;
        let principal = {
            let attack = owner.states.attack.lock().await;
            players
                .iter()
                .find(|(_, s)| attack.kills().has_session(*s))
                .map(|(_, s)| *s)
                .ok_or("queued kill")?
        };
        assert_eq!(
            owner.drain_kill_rewards(principal).await,
            DrainOutcome::Deferred
        );
        let heads: i64 = sqlx::query_scalar("SELECT count(*) FROM game_party_kill_xp_receipts")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(heads, 0);
        tx.rollback().await?;
        h.root.maintain_ready_once().await?;
    }
    let task_board_entry = if matches!(
        task_board_case,
        Case::TaskBoardParty
            | Case::TaskBoardForeign
            | Case::TaskBoardUnbound
            | Case::TaskBoardPrechange
            | Case::CorpseFree
    ) {
        Some(task_board::capture_pending(&owner, &players).await?)
    } else {
        None
    };
    if matches!(task_board_case, Case::TaskBoardPrechange) {
        return task_board::select_after_shared_death(
            &mut owner,
            h,
            &players,
            task_board_entry.ok_or("queued shared death")?,
        )
        .await;
    }
    if matches!(task_board_case, Case::TaskBoardParty) {
        task_board::seal_shared_member_after_death(
            &owner,
            h,
            &players,
            task_board_entry.as_ref().ok_or("queued shared death")?,
        )
        .await?;
    }
    if matches!(task_board_case, Case::TaskBoardUnbound) {
        let session = task_board_entry
            .as_ref()
            .ok_or("task-board pending death")?
            .facts
            .principal
            .session;
        owner
            .states
            .progression_sessions
            .lock()
            .map_err(|_| "progression sessions")?
            .remove(&session);
        assert!(owner.progression_binding(session).is_none());
    }
    let mut forge_replay = None;
    if matches!(case, Case::Replay) || (case.forge() && !matches!(case, Case::ForgeRollback)) {
        let taken = {
            let attack = owner.states.attack.lock().await;
            let session = players
                .iter()
                .find(|(_, s)| attack.kills().has_session(*s))
                .map(|(_, s)| *s)
                .ok_or("queued kill")?;
            match attack.kills().take(session, 2) {
                crate::gameplay_transport::kill_reward::TakeOutcome::Taken(t) => t,
                _ => return Err("queued kill".into()),
            }
        };
        let permit = owner.optional_spell_lane_permit().await.ok_or("lane")?;
        let entry = taken.entry().ok_or("entry")?;
        if case.forge() {
            forge_replay = Some(entry.clone());
        }
        let first = owner
            .settle_party_experience(&permit, entry)
            .await
            .map_err(debug)?;
        drop(first);
        drop(permit);
        let retained_dust = super::forge_creature_fixtures::ledger(&h.pool).await?;
        let (a, b) = join_two(
            async {
                let permit=owner.optional_spell_lane_permit().await.ok_or(crate::durability::character_progression::CharacterProgressionError::AuthorityRejected)?;
                owner.settle_party_experience(&permit,entry).await.map(drop)
            },
            async {
                let permit=owner.optional_spell_lane_permit().await.ok_or(crate::durability::character_progression::CharacterProgressionError::AuthorityRejected)?;
                owner.settle_party_experience(&permit,entry).await.map(drop)
            },
        )
        .await;
        a.map_err(debug)?;
        b.map_err(debug)?;
        assert_eq!(
            super::forge_creature_fixtures::ledger(&h.pool).await?,
            retained_dust,
            "replay preserves capped/lost outcomes byte for byte"
        );
        taken.requeue();
        owner.revision_sequencer = Default::default();
    }
    if matches!(case, Case::Rollback | Case::ForgeRollback) {
        let hex = second_id
            .as_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let function = format!(
            "CREATE FUNCTION party_xp_test_fault() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN IF uuid_send(NEW.character_id)=decode('{hex}','hex') THEN RAISE EXCEPTION 'PARTY_XP_TEST_MEMBER_FAILURE'; END IF; RETURN NEW; END $$"
        );
        sqlx::query(sqlx::AssertSqlSafe(function))
            .execute(&h.pool)
            .await?;
        sqlx::query("CREATE TRIGGER party_xp_test_fault BEFORE INSERT ON game_character_xp_receipts FOR EACH ROW EXECUTE FUNCTION party_xp_test_fault()")
            .execute(&h.pool).await?;
        let principal = {
            let attack = owner.states.attack.lock().await;
            players
                .iter()
                .find(|(_, s)| attack.kills().has_session(*s))
                .map(|(_, s)| *s)
                .ok_or("queued kill")?
        };
        assert_eq!(
            owner.drain_kill_rewards(principal).await,
            DrainOutcome::Deferred
        );
        let counts:(i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM game_character_xp_receipts),(SELECT count(*) FROM game_party_kill_xp_receipts)")
            .fetch_one(&h.pool).await?;
        assert_eq!(counts, (0, 0));
        if case.forge() {
            super::forge_creature_fixtures::assert_no_gain(h).await?;
        }
        let stamina: Vec<i32> = sqlx::query_scalar(
            "SELECT stamina_minutes FROM game_character_build_state ORDER BY character_id LIMIT 3",
        )
        .fetch_all(&h.pool)
        .await?;
        assert!(stamina.iter().all(|value| *value == 2520));
        sqlx::query("DROP TRIGGER party_xp_test_fault ON game_character_xp_receipts")
            .execute(&h.pool)
            .await?;
        sqlx::query("DROP FUNCTION party_xp_test_fault()")
            .execute(&h.pool)
            .await?;
        h.root.maintain_ready_once().await?;
    }
    if matches!(case, Case::PartyLootReconnect | Case::PartyLootModeChanged | Case::PartyLootReceiptWait) {
        let entry = task_board::capture_pending(&owner, &players).await?;
        if matches!(case, Case::PartyLootReceiptWait) {
            use crate::combat::LootDefinitionRef;
            use crate::durability::item_mint::CommittedItemMint;
            use crate::gameplay_transport::item_ref_admission::pinned_index;

            let key = crate::domain::currency::Coin::Gold.production_key();
            let definition = {
                let runtime = owner.runtime.lock().await;
                let revision = pinned_index(&runtime, owner.active_generation)
                    .and_then(|index| index.revision(key))
                    .ok_or("pinned gold coin definition")?;
                LootDefinitionRef::new("Item", key, revision)
            };
            let loot = [(CommittedItemMint {
                transaction_id: id(210),
                event_id: id(211),
                item_instance_id: id(212),
                occurred_at_unix_ms: 1,
                envelope_sha256: [1; 32],
            }, definition, 1)];
            let principal = &entry.facts.principal;
            assert_eq!(
                owner.states.analyser.snapshot(principal.actor, principal.session, 1, None),
                Some(false),
            );
            use crate::gameplay_transport::connection::FreshAdmissionAuthority;
            let mut source = loot_peer.ok_or("loot peer")?;
            source.game_session_id = principal.session;
            source.runtime_actor = Some(principal.actor);
            assert!(owner.server_messages_joined(source));
            enum Change {
                NoticeGeneration,
                AnalyserGeneration,
                ActorFence,
            }
            for change in [Change::NoticeGeneration, Change::AnalyserGeneration, Change::ActorFence] {
                let attack = owner.states.attack.lock().await;
                let mut publication = std::pin::pin!(owner.analyser_loot(&entry, false, true, &loot));
                assert_pending(publication.as_mut()).await;
                {
                    let mut runtime = owner.runtime.try_lock().map_err(|_| "receipt wait retained the runtime lock")?;
                    match change {
                        Change::NoticeGeneration => {
                            source.continuity.connection_generation += 1;
                            assert!(owner.server_messages_joined(source));
                        }
                        Change::AnalyserGeneration => {
                            assert_eq!(
                                owner.states.analyser.snapshot(principal.actor, principal.session, 2, None),
                                Some(false),
                            );
                        }
                        Change::ActorFence => {
                            let transition = runtime.mint_transition_fence().map_err(debug)?;
                            runtime.fence_player_writes(
                                principal.actor,
                                principal.session,
                                ChannelRuntimeV1::transition_fence(transition),
                            ).map_err(debug)?;
                        }
                    }
                }
                drop(attack);
                assert!(publication.await.is_empty(), "stale owner or analyser generation published loot");
            }
        } else {
            use crate::gameplay_transport::connection::FreshAdmissionAuthority;
            use oteryn_protocol_oteryn::analyser::AnalyserItemCount;
            use std::num::{NonZeroU16, NonZeroU32};

            let mut peer = loot_peer.ok_or("loot peer")?;
            let sharing = if matches!(case, Case::PartyLootModeChanged) {
                let (actor, session) = players[1];
                assert!(owner.refresh_source_party_presence(actor, session).await);
                let runtime = owner.runtime.lock().await;
                let party_id = runtime.cached_world_party(actor, session).map_err(debug)?
                    .and_then(|current| current.party_id).ok_or("peer party identity")?;
                Some(crate::gameplay_transport::party_kill_settlement::SharedLootRecipients {
                    party_id,
                    members: vec![(actor, session)],
                })
            } else {
                None
            };
            let mut writer = h.pool.begin().await?;
            // Stall the actual roster statement, without locking a runtime or a spell lane.
            sqlx::query("LOCK TABLE game_party_members IN ACCESS EXCLUSIVE MODE")
                .execute(&mut *writer)
                .await?;
            h.root.maintain_ready_once().await?;
            let items = [(AnalyserItemCount {
                item_type: NonZeroU32::MIN,
                count: NonZeroU16::MIN,
            }, "gold coin".into())];
            let mut publication = std::pin::pin!(owner.party_loot_notice(&entry, &items, None, sharing.as_ref()));
            assert_pending(publication.as_mut()).await;
            {
                let mut runtime = owner.runtime.try_lock().map_err(|_| "roster read retained the runtime lock")?;
                if matches!(case, Case::PartyLootModeChanged) {
                    let (actor, session) = players[1];
                    let mut current = runtime.cached_world_party(actor, session).map_err(debug)?
                        .ok_or("peer party projection")?.clone();
                    assert!(current.shared_xp_enabled);
                    current.shared_xp_enabled = false;
                    current.revision = current.revision.map(|revision| revision + 1);
                    runtime.project_world_party(actor, session, current).map_err(debug)?;
                } else {
                    peer.continuity.connection_generation += 1;
                    assert!(owner.server_messages_joined(peer));
                }
            }
            writer.rollback().await?;
            publication.await;
            if matches!(case, Case::PartyLootModeChanged) {
                use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
                let Some(notice) = owner.take_server_notice(peer) else {
                    return Err("mode change should preserve the chat notice".into());
                };
                assert!(matches!(
                    &notice.message,
                    ServerMessage::PartyLoot(loot) if loot.tracker.is_none()
                ), "stale shared XP mode credited the tracker: {notice:?}");
                return Ok(());
            }
            assert!(owner.take_server_notice(peer).is_none(), "previous generation's roster reached the successor");
            owner.party_loot_notice(&entry, &items, None, sharing.as_ref()).await;
            assert!(owner.take_server_notice(peer).is_some(), "the current generation should receive loot");
        }
        return Ok(());
    }
    if matches!(case, Case::PartyLootRetry) {
        // The real shared XP transaction fails, but the independent corpse mint can commit.
        sqlx::raw_sql(
            "CREATE FUNCTION test_retry_party_xp() RETURNS trigger LANGUAGE plpgsql AS $$
             BEGIN RAISE EXCEPTION 'injected party XP retry' USING ERRCODE = '40001'; END $$;
             CREATE TRIGGER test_retry_party_xp BEFORE INSERT ON game_party_kill_xp_receipts
             FOR EACH ROW EXECUTE FUNCTION test_retry_party_xp()",
        )
        .execute(&h.pool).await?;
        assert_eq!(owner.drain_kill_rewards(players[0].1).await, DrainOutcome::Deferred);
        let (xp, coins): (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_party_kill_xp_receipts),
                    (SELECT count(*) FROM game_item_instances i
                     JOIN game_item_corpse_container_entries e USING(item_instance_id)
                     JOIN game_item_ground_locations g ON g.item_instance_id = e.parent_item_instance_id
                     WHERE i.definition_production_key = $1)",
        )
        .bind(crate::domain::currency::Coin::Gold.production_key())
        .fetch_one(&h.pool).await?;
        assert_eq!((xp, coins), (0, 1), "only the loot committed before retry");
        sqlx::raw_sql(
            "DROP TRIGGER test_retry_party_xp ON game_party_kill_xp_receipts;
             DROP FUNCTION test_retry_party_xp()",
        )
        .execute(&h.pool).await?;
        h.root.maintain_ready_once().await?;
    }
    if let Some(end) = listed_end {
        let members = [&first_id, &second_id].map(|id| *id.as_bytes());
        listed::settle_and_save(&mut owner, h, &players, members, end).await?;
    } else if matches!(case, Case::PartyLootLock) {
        assert_party_loot_does_not_wait_for_world_lock(&owner, h, players[0].1).await?;
    } else if matches!(case, Case::Concurrent) {
        let (a, b) = join_two(
            owner.drain_kill_rewards(players[0].1),
            owner.drain_kill_rewards(players[1].1),
        )
        .await;
        // Native semantic-pass admission can defer the contender before it reaches the
        // lane. A typed loser stays queued; retry must finish without duplicating XP.
        assert!(matches!(
            (a, b),
            (DrainOutcome::Drained, DrainOutcome::Drained)
                | (DrainOutcome::Drained, DrainOutcome::Deferred)
                | (DrainOutcome::Deferred, DrainOutcome::Drained)
        ));
        h.root.maintain_ready_once().await?;
        for (_, session) in &players {
            assert_eq!(
                owner.drain_kill_rewards(*session).await,
                DrainOutcome::Drained
            );
        }
    } else {
        for (_, session) in &players {
            assert_eq!(
                owner.drain_kill_rewards(*session).await,
                DrainOutcome::Drained
            );
        }
    }
    if let Some(peer) = loot_peer {
        use crate::gameplay_transport::connection::FreshAdmissionAuthority;
        use oteryn_protocol_oteryn::analyser::decode_analyser_facts;
        let mut panel = oteryn_client_ui::analyser::Panel {
            selected: true,
            ..Default::default()
        };
        while let Some(bytes) = owner.analyser_next(peer).await {
            let facts = decode_analyser_facts(&bytes).map_err(debug)?;
            oteryn_client_ui::analyser::protocol::apply_at(&mut panel, &facts, 1);
        }
        assert_eq!((panel.gold, panel.loot_items), (0, 0), "peer personal loot");
        let (mut reader, mut writer) = tokio::io::duplex(8 * 1024);
        let mut peer = peer;
        let mut sequence = 0;
        crate::gameplay_transport::connection::test_drain_server_notices(
            &mut writer, &owner, &mut peer, &mut sequence,
        ).await.ok_or("loot notice egress")?;
        drop(writer);
        assert_eq!(sequence, 1, "one peer loot notice for the committed coin drop");
        let frame = crate::gameplay_transport::tcp_tls::read_frame(&mut reader).await?;
        let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&frame).map_err(debug)?;
        let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload()).map_err(debug)?;
        use oteryn_protocol_oteryn::zones_nologout::{
            DELTA_TYPE_PARTY_LOOT_NOTICE_V1, decode_party_loot_notice,
        };
        assert_eq!(delta.delta_type, DELTA_TYPE_PARTY_LOOT_NOTICE_V1);
        let notice = decode_party_loot_notice(delta.payload).map_err(debug)?;
        assert!(notice.text.starts_with("Loot of Rat:"), "{notice:?}");
        if matches!(case, Case::PartyLootShared | Case::PartyLootRetry | Case::PartyLootInactive) {
            let shared: bool = sqlx::query_scalar("SELECT shared FROM game_party_kill_xp_receipts")
                .fetch_one(&h.pool).await?;
            assert_eq!(shared, matches!(case, Case::PartyLootShared | Case::PartyLootRetry));
        }
        assert_eq!(notice.tracker.is_some(), matches!(case, Case::PartyLootShared | Case::PartyLootRetry));
        if let Some(tracker) = &notice.tracker {
            oteryn_client_ui::analyser::protocol::party_loot_tracker(
                &mut panel, tracker.race, &tracker.items, notice.dropped_tracker_fragments,
            );
            let tracker_panel = &panel.reports[oteryn_client_ui::analyser::Tool::LootTracker.key()];
            assert_eq!(tracker_panel.loot_drops.len(), 1);
            assert_eq!((panel.gold, panel.loot_items), (0, 0), "shared tracker");
        }
        assert!(owner.take_server_notice(peer).is_none());
        return Ok(());
    }
    if t94_case {
        t94::verify(h, &recovery).await?;
    }
    if let Some(entry) = task_board_entry {
        task_board::assert_replay(
            &mut owner,
            h,
            &players,
            entry,
            matches!(
                task_board_case,
                Case::TaskBoardParty | Case::TaskBoardUnbound | Case::CorpseFree
            ),
        )
        .await?;
    }
    if matches!(task_board_case, Case::CorpseFree) {
        let (base, shared): (i64, bool) = sqlx::query_as(
            "SELECT base_xp, shared FROM game_party_kill_xp_receipts WHERE creature_key='oteryn:creature.rat'",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!((base, shared), (5, true));
        h.root.maintain_ready_once().await?;
        assert!(owner.flush_daily_kill_statistics().await);
        let physical: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_statistics_creature_deaths d JOIN game_party_kill_xp_receipts x USING (death_key) WHERE d.creature_key='oteryn:creature.rat'",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(physical, 1, "physical statistics use the same death key");
        let (bestiary, mints): (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_character_bestiary_kill_receipts WHERE race_key='oteryn:creature.rat'), (SELECT count(*) FROM game_item_mint_receipts)",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(
            (bestiary, mints),
            (1, 0),
            "Bestiary credit with zero corpse or loot MINTs"
        );
    }
    if matches!(task_board_case, Case::TaskBoardUnbound) {
        let counts: (i64, i64) = sqlx::query_as("SELECT (SELECT count(*) FROM game_character_xp_receipts),(SELECT count(*) FROM game_character_bestiary_kill_receipts)")
            .fetch_one(&h.pool).await?;
        assert_eq!(
            counts,
            (0, 0),
            "task credit does not manufacture a progression binding"
        );
        println!("<TASK_BOARD> POSTGRES_CASE_COMPLETED: party_credit_without_progression_binding");
        return Ok(());
    }
    if matches!(case, Case::EliteNoShared) {
        return task_board::assert_elite_last_kill(&owner, h, &players).await;
    }
    if case.forge() {
        if let Some(entry) = forge_replay {
            let session = entry.facts.principal.session;
            let retained = super::forge_creature_fixtures::ledger(&h.pool).await?;
            assert_eq!(
                owner.states.attack.lock().await.kills().append(entry),
                crate::gameplay_transport::kill_reward::AppendOutcome::Queued
            );
            owner.revision_sequencer = Default::default();
            assert_eq!(
                owner.drain_kill_rewards(session).await,
                DrainOutcome::Drained
            );
            assert_eq!(super::forge_creature_fixtures::ledger(&h.pool).await?, retained);
        }
        return super::forge_creature_fixtures::assert_receipts(h, case).await;
    }
    let rows:Vec<(Vec<u8>,i64)>=sqlx::query_as("SELECT uuid_send(character_id),xp_awarded FROM game_party_kill_xp_members ORDER BY character_id").fetch_all(&h.pool).await?;
    let first_award = rows
        .iter()
        .filter(|r| r.0 == first_id.as_bytes())
        .map(|r| r.1)
        .sum::<i64>();
    let second_award = rows
        .iter()
        .filter(|r| r.0 == second_id.as_bytes())
        .map(|r| r.1)
        .sum::<i64>();
    // Every Character here is level 1: the Global low-level bonus (+100%) doubles each award.
    if event_modifiers {
        // The second member's neutral share is 3. Apply 40% Prey, then
        // 50% Store and 100% low-level bonuses, add 2 event XP and halve for stamina.
        assert_eq!((first_award, second_award), (8, 6));
    } else if double_experience {
        // The event share rounds to 7 before the low-level bonus adds the neutral share of 4.
        assert_eq!((first_award, second_award), (11, 11));
    } else if matches!(case, Case::Inactive) {
        assert_eq!((first_award, second_award), (10, 0));
    } else if matches!(case, Case::Concurrent) {
        assert_eq!((first_award, second_award), (22, 22));
    } else if matches!(case, Case::Foreign) {
        let foreign = third
            .as_ref()
            .ok_or("third character")?
            .current_character_lease()
            .character_id();
        let award = rows
            .iter()
            .filter(|r| r.0 == foreign.as_bytes())
            .map(|r| r.1)
            .sum::<i64>();
        let (leader, staged) = foreign_staged.ok_or("staged foreign damage")?;
        // The member's lethal hit on one HP credits exactly 1 (damage_ledger.rs:731-737).
        let total = leader + staged + 1;
        // PARTY-XP-1, restated: the rat's base XP (experience 5) splits by real damage.
        // The party keeps floor(5 * (leader + member) / total). A monk and a knight add
        // 30%, and each member's equal share rounds up: ceil(pool * 130 / 200). The solo
        // foreign Character keeps floor(5 * foreign / total). Level 1 doubles each award.
        let pool = 5 * (leader + 1) / total;
        let member = i64::try_from(2 * (pool * 130).div_ceil(200))?;
        let outside = i64::try_from(2 * (5 * staged / total))?;
        assert!(
            member > 0 && outside > 0,
            "leader={leader}, foreign={staged}"
        );
        assert_eq!(
            (first_award, second_award, award),
            (member, member, outside),
            "leader={leader}, foreign={staged}"
        );
    } else if matches!(case, Case::Exhausted) {
        assert_eq!((first_award, second_award), (8, 0));
    } else if matches!(case, Case::Pz) {
        assert!(
            first_award > 0 && second_award > 0,
            "both damage contributors earn XP: first={first_award}, second={second_award}"
        );
        assert!(first_award + second_award <= 10);
        let shared: bool = sqlx::query_scalar("SELECT shared FROM game_party_kill_xp_receipts")
            .fetch_one(&h.pool)
            .await?;
        assert!(!shared);
    } else {
        assert_eq!(
            (first_award, second_award),
            if matches!(case, Case::Modifiers) {
                (6, 4)
            } else if cake_xp_active {
                // The Cave Rat's 10 base XP gives each member a share of 7.
                // Cake rounds the Premium share to 10 before level and stamina.
                (30, 14)
            } else if bewitched_success {
                let percent = bewitched.as_ref().ok_or("Bewitched rule")?.0.experience_percent;
                // Shared fixture awards 8 XP from a neutral share of 4 at level one.
                let award = (4 + 4 * percent / 100) * 2;
                (award, award)
            } else if cake_case {
                (21, 14)
            } else {
                (8, 8)
            }
        );
    }
    if cake_world_bonus {
        super::cake_world_bonus_fixtures::assert_regeneration(&owner, &players, cake_xp_active)
            .await?;
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_party_kill_xp_receipts")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(
        count,
        if matches!(case, Case::Concurrent) {
            2
        } else {
            1
        }
    );
    let xp: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_xp_receipts")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(
        xp,
        if matches!(case, Case::Concurrent) {
            4
        } else if matches!(case, Case::Foreign) {
            3
        } else if matches!(case, Case::Inactive | Case::Exhausted) {
            1
        } else {
            2
        }
    );
    if matches!(case, Case::Modifiers) {
        let grade:(i16,i16,i32)=sqlx::query_as("SELECT prey_grade,prey_percent,stamina_minutes FROM game_party_kill_xp_members WHERE character_id=encode($1,'hex')::uuid")
            .bind(second_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(grade, (10, 40, 840));
        let remaining: i32 =
            sqlx::query_scalar("SELECT hunting_s_left FROM game_character_prey_slots")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(remaining, 7200);
    }
    eprintln!("PARTY-XP-1 POSTGRES_ASSERTIONS_COMPLETED receipts={xp}");
    Ok(())
}

#[path = "party_xp/support.rs"]
mod support;

use super::character_build_fixtures::{fixture_fist_damage, initialize_build};

use support::join_two;

#[path = "party_xp/listed.rs"]
mod listed;

#[path = "party_xp/task_board.rs"]
mod task_board;

#[path = "party_xp/t94.rs"]
mod t94;

async fn assert_party_loot_does_not_wait_for_world_lock(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    principal: crate::foundation::GameSessionId,
) -> TestResult {
    // Queue a World writer behind the mint transaction, after the authoritative
    // XP reads have finished. Its lock is retained through the entire notice path.
    const GATE: i32 = 1849;
    let mut gate = h.pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(46, $1)")
        .bind(GATE)
        .execute(&mut *gate)
        .await?;
    let world_lock: i32 = sqlx::query_scalar("SELECT hashtext(encode($1, 'hex'))")
        .bind(owner.world_id.as_bytes().as_slice())
        .fetch_one(&h.pool)
        .await?;
    // Only the integer gate namespace key is interpolated into the test DDL.
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "CREATE FUNCTION party_loot_hold_world() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
            IF NEW.loot_purpose_key <> 'CORPSE_MATERIALIZATION' THEN
                PERFORM pg_advisory_xact_lock(45, hashtext(encode(uuid_send(NEW.death_world_id), 'hex')));
                PERFORM pg_advisory_xact_lock(46, {GATE});
            END IF;
            RETURN NEW;
        END $$;
        CREATE TRIGGER party_loot_hold_world BEFORE INSERT ON game_item_mint_receipts
            FOR EACH ROW EXECUTE FUNCTION party_loot_hold_world();"
    ))).execute(&h.pool).await?;
    let wait_for_waiter = |namespace: i32, key: i32| async move {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE locktype = 'advisory'
                 AND database = (SELECT oid FROM pg_database WHERE datname = current_database())
                 AND objsubid = 2 AND classid::bigint = ($1::bigint & 4294967295)
                 AND objid::bigint = ($2::bigint & 4294967295) AND NOT granted)",
            )
            .bind(i64::from(namespace))
            .bind(i64::from(key))
            .fetch_one(&h.pool)
            .await?;
            if waiting {
                return Ok::<(), sqlx::Error>(());
            }
            tokio::task::yield_now().await;
        }
    };
    let mut writer = h.pool.begin().await?;
    let mut drain = std::pin::pin!(owner.drain_kill_rewards(principal));
    let mut at_mint = std::pin::pin!(tokio::time::timeout(
        Duration::from_secs(10),
        wait_for_waiter(46, GATE)
    ));
    tokio::select! {
        outcome = &mut drain => return Err(format!("kill finished before the mint barrier: {outcome:?}").into()),
        ready = &mut at_mint => ready??,
    }
    let early = {
        let mut acquire = std::pin::pin!(
            sqlx::query("SELECT pg_advisory_xact_lock(45, $1)")
                .bind(world_lock)
                .execute(&mut *writer)
        );
        let mut queued = std::pin::pin!(tokio::time::timeout(
            Duration::from_secs(5),
            wait_for_waiter(45, world_lock)
        ));
        tokio::select! {
            result = &mut acquire => {
                result?;
                return Err("World writer acquired the lock before the mint released it".into());
            },
            ready = &mut queued => ready??,
        }
        gate.rollback().await?;
        tokio::select! {
            result = &mut acquire => {
                result?;
                None
            },
            outcome = &mut drain => {
                acquire.await?;
                Some(outcome)
            },
        }
    };
    let outcome = if let Some(outcome) = early {
        outcome
    } else {
        tokio::time::timeout(Duration::from_secs(5), async {
            tokio::select! {
                waiting = wait_for_waiter(45, world_lock) => {
                    waiting?;
                    Err("committed kill waited for the World writer".into())
                },
                outcome = &mut drain => Ok::<_, Box<dyn std::error::Error>>(outcome),
            }
        })
        .await??
    };
    assert_eq!(outcome, DrainOutcome::Drained);
    assert!(owner.spell_lane_permit().await.is_ok());
    writer.rollback().await?;
    Ok(())
}


async fn assert_pending(mut future: std::pin::Pin<&mut impl std::future::Future>) {
    std::future::poll_fn(|cx| {
        assert!(future.as_mut().poll(cx).is_pending(), "publication did not reach the barrier");
        std::task::Poll::Ready(())
    }).await;
}
