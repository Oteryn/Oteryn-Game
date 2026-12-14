use super::arena_match_fixtures::fixture as arena_fixture;
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::durability::tibiadrome::{Progress, Record};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority,
};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_dev_client::client_runtime::raw_feature::GatedCommandResult;
use oteryn_dev_client::client_ui::arena::{self as panel, ArenaPanel, Intent};
use oteryn_protocol_oteryn::arena::{self as wire, ArenaAction, DromeAction, DromeResult};

#[allow(
    clippy::duplicate_mod,
    reason = "Reuse the private source hall fixture from a separate auto-mounted test"
)]
#[path = "support/reaudit_arena_lifecycle/source.rs"]
mod source_hall;

#[test]
fn f_w17_drome_client_sees_native_wave_cooldown_and_rotation_potion() -> TestResult {
    drome_case(
        "f_w17_drome_client_sees_native_wave_cooldown_and_rotation_potion",
        false,
    )
}

#[test]
fn f_w17_drome_reconnect_keeps_the_active_wave_and_rejects_the_old_controller() -> TestResult {
    drome_case(
        "f_w17_drome_reconnect_keeps_the_active_wave_and_rejects_the_old_controller",
        true,
    )
}

fn drome_case(name: &'static str, reconnect: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(reconnect).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Drome test thread panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(reconnect: bool) -> TestResult {
    run(async move |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "f_w17_drome", false, false).await?;
        super::reset();
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let active = controller.active().ok_or("active generation")?;
        let native = active.native_gameplay().ok_or("native content")?;
        let world = source_hall::world(deps.admitted.world_id, deps.admitted.channel_id, native)?;
        arena_fixture::runtime_at(&mut deps, active, &pin, &world, source_hall::ENTRY)?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let recovery = if reconnect {
            Some(super::house_transfer_fixtures::RecoverySource::start(&harness).await?)
        } else {
            None
        };
        let mut owner = deps.owner(&harness, &authority);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();

        let mut admitted = deps.admitted;
        let session = admitted.game_session_id;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6, 17, 170])
                .ok_or("arena capability")?;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("fence")?;
        admitted.item_fence = Some(fence.item_fence());
        {
            let runtime = deps.runtime.lock().await;
            owner
                .states
                .spell_states
                .lock()
                .await
                .initialize(
                    &runtime,
                    deps.actor,
                    session,
                    crate::spell::cast::CharacterCastFacts {
                        vocation: crate::spell::Vocation::Knight,
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now(),
                )
                .ok_or("spell initialization")?;
        }
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(active.identity().server_artifact_digest().as_slice())
            .bind(active.identity().client_artifact_digest().as_slice())
            .bind(world.frame_binding_digest(deps.admitted.world_id).as_slice())
            .execute(&harness.pool).await?;
        super::item_look_fixtures::seed_main_backpack(
            &harness,
            &[("oteryn:item.tibia.i3031", 1); 20],
        )
        .await?;
        arena_fixture::equip_sword(&harness).await?;
        owner.admit_progression_session(&mut admitted).await;
        arena_fixture::train_character(&owner, session).await?;
        let binding = owner
            .progression_binding(session)
            .ok_or("character progression")?;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("fence")?;
        owner
            .root
            .commit_character_experience(
                &authority,
                owner.holder,
                fence,
                ExperienceAwardRequest {
                    occurrence: ExperienceRewardOccurrence::from_bytes(id(93)).map_err(debug)?,
                    amount: oteryn_simulation_determinism::ExactI64::new(27_393_800),
                    context: binding.context.clone(),
                    policy_revision: binding.policy_revision.clone(),
                    reward_revision: binding.reward_revision.clone(),
                    policy: binding.policy.clone(),
                },
            )
            .await
            .map_err(debug)?;

        let progression = owner
            .root
            .read_character_progression(&authority, fence.character_id)
            .await?
            .ok_or("Drome eligibility progression")?;
        assert!(progression.level >= 50);
        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                .fetch_one(&harness.pool)
                .await?;
        // TibiaWiki, Tibiadrome: rotations last two weeks and the health curve
        // is base HP times 1.039^wave. Seed a prior starting level to exercise it.
        let rotation = u32::try_from(now)? / 1_209_600;
        let cut = (rotation + 1) * 1_209_600;
        harness.root.set_test_quest_clock(i64::from(cut - 1))?;
        let start = Record {
            progress: Progress {
                rotation,
                start: 10,
                ..Progress::default()
            },
            ..Record::default()
        };
        sqlx::query("INSERT INTO game_character_tibiadrome(character_id,body) VALUES(encode($1,'hex')::uuid,$2)")
            .bind(id(41).as_slice()).bind(serde_json::to_value(start)?)
            .execute(&harness.pool).await?;

        let mut client = ArenaPanel {
            selected: true,
            ..ArenaPanel::default()
        };
        let bag_before = owner
            .root
            .read_character_backpack(&authority, fence.character_id)
            .await?;
        let premium_locked =
            client_command(&owner, &mut admitted, &mut client, DromeAction::Enter).await?;
        assert_eq!(
            (
                premium_locked.disposition,
                premium_locked.phase,
                premium_locked.points
            ),
            (3, 0, 0)
        );
        assert!(panel::panel_text(&client).contains("Premium and level 50 required"));
        assert_eq!(
            owner
                .root
                .read_character_backpack(&authority, fence.character_id)
                .await?,
            bag_before
        );
        let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
        harness
            .root
            .latch_premium_activation(
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await
            .map_err(debug)?;
        let premium = SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(harness.root.clone()),
        );
        owner.premium_coordinator = Some(&premium);
        owner.admit_premium(id(40), session);
        let build = owner
            .root
            .read_character_build_state(&authority, fence.character_id)
            .await?;
        {
            let runtime = deps.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            assert!(states.load_owned_build(&runtime, deps.actor, session, &build));
            let state = states
                .get_mut(&runtime, deps.actor, session)
                .ok_or("Drome combat state")?;
            state.restore_saved_vitals(200, 100);
        }
        let entered =
            client_command(&owner, &mut admitted, &mut client, DromeAction::Enter).await?;
        assert_eq!(
            (
                entered.disposition,
                entered.phase,
                entered.wave,
                entered.remaining
            ),
            (1, 1, 10, 8)
        );
        assert!(panel::panel_text(&client).contains("Preparation: wave 10"));
        let fighting_at = std::time::Instant::now() + std::time::Duration::from_secs(8);
        {
            let mut runtime = deps.runtime.lock().await;
            crate::gameplay_transport::tibiadrome::tick_at(&owner, &mut runtime, fighting_at);
        }
        let fighting =
            client_command(&owner, &mut admitted, &mut client, DromeAction::Status).await?;
        assert_eq!(
            (fighting.disposition, fighting.phase, fighting.wave),
            (1, 2, 10)
        );
        assert!(panel::panel_text(&client).contains("Fighting: wave 10"));
        // TibiaWiki, Tibiadrome / Combat and Preparation Phases, lists all five
        // source profiles, and four opponents for a single participant.
        let expected = [
            ("oteryn:creature.domestikion", 750, 1100),
            ("oteryn:creature.hoodinion", 800, 1173),
            ("oteryn:creature.mearidion", 850, 1246),
            ("oteryn:creature.murmillion", 1100, 1613),
            ("oteryn:creature.scissorion", 950, 1393),
        ];
        let targets = {
            let runtime = deps.runtime.lock().await;
            for (key, base, _) in expected {
                assert_eq!(
                    runtime.companion_policy(key).map_err(debug)?.maximum_health,
                    base
                );
            }
            let mut targets = Vec::new();
            for creature in runtime.visible_entities().creatures {
                if runtime.is_tibiadrome(creature.actor) {
                    let snapshot = runtime.companion_snapshot(creature.actor).map_err(debug)?;
                    let (_, _, scaled) = expected
                        .iter()
                        .find(|(key, _, _)| *key == snapshot.state.policy.definition_key)
                        .ok_or("unqualified Drome wave profile")?;
                    assert_eq!(
                        (snapshot.health, snapshot.maximum_health),
                        (*scaled, *scaled)
                    );
                    targets.push(creature.actor);
                }
            }
            targets
        };
        assert_eq!(targets.len(), 4);
        if reconnect {
            let previous = admitted;
            let before = stored_run(&harness).await?;
            assert!(before.active && !before.preparing);
            super::e2e_eqp_wire::publish_loss(&owner, previous).await?;
            let token = super::house_transfer_fixtures::RecoverySource::token(92)?;
            admitted = super::house_transfer_fixtures::resume_same_session(
                &owner,
                session,
                &token,
                92,
                previous.continuity.selected_capabilities.as_slice(),
            )
            .await?;
            assert_eq!(
                admitted.continuity.connection_generation,
                previous.continuity.connection_generation + 1
            );
            assert_eq!(admitted.runtime_actor, previous.runtime_actor);
            let cheat = wire::encode_match_request(ArenaAction::Drome(DromeAction::Leave))
                .map_err(debug)?;
            assert!(
                owner
                    .arena_match_command(previous, admitted.continuity.next_command_id, &cheat)
                    .await
                    .is_none()
            );
            let resumed =
                client_command(&owner, &mut admitted, &mut client, DromeAction::Status).await?;
            assert_eq!(
                (
                    resumed.disposition,
                    resumed.phase,
                    resumed.wave,
                    resumed.level
                ),
                (1, 2, 10, 0)
            );
            let after = stored_run(&harness).await?;
            assert_eq!(
                (after.run, after.session, after.generation),
                (before.run, before.session, before.generation)
            );
            let runtime = deps.runtime.lock().await;
            assert!(
                targets
                    .iter()
                    .all(|target| runtime.contains_live_creature(*target))
            );
            return Ok(());
        }
        let (first, others) = targets.split_first().ok_or("Drome opponent")?;
        arena_fixture::fight(&mut owner, &mut admitted, deps.actor, *first).await?;
        // The shared melee fixture advances three seconds per turn. Use the
        // canonical combat writer for the remaining lethals so that fixture
        // time does not place the four victories beyond the wave deadline.
        {
            use crate::foundation::runtime_actor_spell_types::{
                OwnerCombatBatch, OwnerCombatChange, OwnerCombatEffect, SpellOccurrenceBinding,
            };
            let mut runtime = deps.runtime.lock().await;
            for &target in others {
                let now = owner.owner_now();
                let batch = OwnerCombatBatch {
                    caster: deps.actor,
                    attacker: crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                        .map_err(debug)?,
                    current_lease_generation: fence.character_lease_generation,
                    command: crate::foundation::CommandRef::new(
                        session,
                        crate::foundation::CommandId::new(900 + u64::from(target.actor_local_id()))
                            .map_err(debug)?,
                    ),
                    occurrence: SpellOccurrenceBinding {
                        id: "f-w17:drome-lethal".into(),
                        revisions: ["r1"; 5].map(str::to_owned),
                    },
                    binding: b"f-w17-drome-lethal".to_vec(),
                    anchor: None,
                    now_us: Some(now),
                    now_ms: now.get() / 1_000,
                    effects: vec![OwnerCombatEffect {
                        target,
                        sub_ordinal: 0,
                        change: OwnerCombatChange::Damage {
                            target_atom: runtime
                                .creature_spell_target_atom(target)
                                .map_err(debug)?,
                            magnitude: runtime.companion_snapshot(target).map_err(debug)?.health,
                        },
                    }],
                    deferred: None,
                };
                let staged = runtime.stage_spell_batch(&batch).map_err(debug)?;
                let receipt = runtime.commit_spell_batch(staged).map_err(debug)?;
                assert!(receipt.applied);
                let mut death = runtime.borrow_combat_death();
                let lethal = death.committed_lethal_receipt(target).map_err(debug)?;
                death.project_committed_lethal(lethal).map_err(debug)?;
            }
        }
        // The normal owner poll consumes combat receipts before the client refreshes.
        for _ in 0..128 {
            owner.clock_origin -= std::time::Duration::from_secs(1);
            owner.drain_monster_melee().await;
            let reply =
                client_command(&owner, &mut admitted, &mut client, DromeAction::Status).await?;
            if reply.wave == 11 {
                break;
            }
        }
        let cleared = client.drome.ok_or("Drome wave status")?;
        assert_eq!(
            (cleared.phase, cleared.wave, cleared.level, cleared.start),
            (1, 11, 11, 11)
        );
        assert!(panel::panel_text(&client).contains("Preparation: wave 11"));
        let stored = stored_run(&harness).await?;
        assert!(stored.active && stored.preparing);
        assert_eq!(stored.session, *session.as_bytes());
        assert_eq!(
            (
                stored.wave,
                stored.completed,
                stored.progress.level,
                stored.progress.waves
            ),
            (11, 1, 11, 1)
        );
        let left = client_command(&owner, &mut admitted, &mut client, DromeAction::Leave).await?;
        assert_eq!((left.phase, left.cooldown), (0, 3600));
        let cooled = client_command(&owner, &mut admitted, &mut client, DromeAction::Enter).await?;
        assert_eq!(
            (cooled.disposition, cooled.phase, cooled.cooldown),
            (4, 0, 3600)
        );
        assert_eq!(
            owner
                .root
                .read_character_backpack(&authority, fence.character_id)
                .await?,
            bag_before
        );

        // TibiaWiki, Tibiadrome / Rewards: 10 points per completed rotation
        // level and three potions for the top five.
        seed_rotation_rivals(&harness, rotation).await?;
        assert_eq!(harness.root.advance_test_quest_clock(1)?, i64::from(cut));
        let full =
            client_command(&owner, &mut admitted, &mut client, DromeAction::ClaimPotion).await?;
        assert_eq!((full.disposition, full.points, full.potions), (8, 110, 3));
        assert!(panel::panel_text(&client).contains("Inventory full"));
        let before_award: (i64, i32, i32) = sqlx::query_as(
            "SELECT rank,potions,claimed FROM game_tibiadrome_awards WHERE character_id=encode($1,'hex')::uuid AND rotation=$2",
        ).bind(id(41).as_slice()).bind(i64::from(rotation)).fetch_one(&harness.pool).await?;
        assert_eq!(before_award, (1, 3, 0));
        let ranked: Vec<(i64, i64, i32)> = sqlx::query_as(
            "SELECT s.experience,a.rank,a.potions
             FROM game_tibiadrome_awards a JOIN game_tibiadrome_scores s USING(world_id,rotation,character_id)
             WHERE a.rotation=$1 AND a.character_id<>encode($2,'hex')::uuid ORDER BY a.rank",
        ).bind(i64::from(rotation)).bind(id(41).as_slice()).fetch_all(&harness.pool).await?;
        let expected: Vec<_> = (2_i64..=20)
            .map(|rank| {
                let potions = match rank {
                    2..=5 => 3,
                    6..=10 => 2,
                    _ => 1,
                };
                (rank - 1, rank, potions)
            })
            .collect();
        assert_eq!(
            ranked, expected,
            "experience orders equal levels before the potion thresholds"
        );

        // Remove one seeded fixture slot so the same entitlement can be retried.
        let mut tx = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        let removed = sqlx::query("DELETE FROM game_item_container_entries WHERE character_id=encode($1,'hex')::uuid AND placement_ordinal=20")
            .bind(id(41).as_slice()).execute(&mut *tx).await?;
        assert_eq!(removed.rows_affected(), 1);
        tx.commit().await?;
        let claim_id = admitted.continuity.next_command_id;
        let claim =
            client_command(&owner, &mut admitted, &mut client, DromeAction::ClaimPotion).await?;
        assert_eq!(
            (
                claim.disposition,
                claim.phase,
                claim.level,
                claim.points,
                claim.potions
            ),
            (1, 0, 0, 110, 2)
        );
        assert!(panel::panel_text(&client).contains("Unclaimed potions: 2"));
        let replay_payload =
            wire::encode_match_request(ArenaAction::Drome(DromeAction::ClaimPotion))
                .map_err(debug)?;
        let (status, replay) = super::guild_wire_fixtures::exchange(
            &owner,
            &mut admitted,
            claim_id,
            wire::COMMAND_TYPE_ARENA_MATCH,
            &replay_payload,
        )
        .await?;
        assert_eq!(
            status,
            oteryn_protocol_oteryn::CommandStatus::DuplicateReplay
        );
        assert_eq!(DromeResult::decode(&replay).map_err(debug)?, claim);
        let receipt: (i32, i64, i64) = sqlx::query_as(
            "SELECT claimed,
                    (SELECT count(*) FROM game_reward_claim_mint_receipts WHERE game_session_id=encode($3,'hex')::uuid AND command_id=$4::text::numeric),
                    (SELECT count(*) FROM game_item_fee_burns)
             FROM game_tibiadrome_awards WHERE character_id=encode($1,'hex')::uuid AND rotation=$2",
        ).bind(id(41).as_slice()).bind(i64::from(rotation))
         .bind(session.as_bytes().as_slice()).bind(claim_id.to_string()).fetch_one(&harness.pool).await?;
        assert_eq!(receipt, (1, 1, 0));
        Ok(())
    })
}

async fn client_command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    client: &mut ArenaPanel,
    action: DromeAction,
) -> TestResult<DromeResult> {
    let intent = Intent::Action(ArenaAction::Drome(action));
    let request = panel::request(client, intent).ok_or("Drome panel request")?;
    assert_eq!((request.capability, request.kind), (170, 436));
    let command_id = admitted.continuity.next_command_id;
    let mut recording = Vec::new();
    let (status, payload, _, _) = super::guild_wire_fixtures::exchange_capture(
        owner,
        admitted,
        command_id,
        request.kind,
        |_| Ok(request.payload),
        false,
        &mut recording,
    )
    .await?;
    let envelope = oteryn_protocol_oteryn::decode_wire_envelope(
        recording.last().ok_or("recorded Drome reply")?,
    )
    .map_err(debug)?;
    assert_eq!(
        envelope.message_type(),
        oteryn_protocol_oteryn::MessageType::CommandResult
    );
    let recorded =
        oteryn_protocol_oteryn::decode_command_result(envelope.payload()).map_err(debug)?;
    assert_eq!(
        (recorded.command_id, recorded.status, recorded.payload),
        (command_id, status, payload.as_slice())
    );
    assert_eq!(
        recorded.status,
        oteryn_protocol_oteryn::CommandStatus::Accepted
    );
    assert!(panel::apply_result(
        client,
        &GatedCommandResult {
            command_id: recorded.command_id,
            status: recorded.status,
            server_sequence: envelope.server_sequence(),
            payload: recorded.payload.to_vec(),
        }
    ));
    assert!(client.pending.is_none());
    client
        .drome
        .ok_or_else(|| "decoded native Drome reply missing".into())
}

// Seed scores with equal levels and reverse input order so the published tiebreaker
// and ranks 5/6, 10/11 and 20/21 are visible in the real rollover transaction.
async fn seed_rotation_rivals(harness: &Harness, rotation: u32) -> TestResult {
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let rivals = sqlx::query(
        "WITH rivals AS (
            INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,
                profile_revision,ruleset_revision,content_revision,starter_template_revision,name,sex)
            SELECT game_character_uuid_v7(),account_id,world_id,1,1,profile_revision,ruleset_revision,
                content_revision,starter_template_revision,'Drome Rival '||chr(64+n),sex
            FROM game_character_roots CROSS JOIN generate_series(20,1,-1) AS numbers(n)
            WHERE character_id=encode($1,'hex')::uuid
            RETURNING character_id,world_id,name
         )
         INSERT INTO game_tibiadrome_scores(world_id,rotation,character_id,level,experience)
         SELECT world_id,$2,character_id,10,ascii(right(name,1))-64 FROM rivals",
    ).bind(id(41).as_slice()).bind(i64::from(rotation)).execute(&mut *tx).await?;
    assert_eq!(rivals.rows_affected(), 20);
    tx.commit().await?;
    Ok(())
}

async fn stored_run(harness: &Harness) -> TestResult<Record> {
    let body: serde_json::Value = sqlx::query_scalar(
        "SELECT body FROM game_character_tibiadrome WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&harness.pool)
    .await?;
    Ok(serde_json::from_value(body)?)
}
