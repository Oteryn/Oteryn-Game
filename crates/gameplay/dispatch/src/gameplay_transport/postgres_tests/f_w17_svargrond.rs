use super::arena_match_fixtures::fixture as arena_fixture;
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority,
};
use oteryn_dev_client::client_runtime::raw_feature::GatedCommandResult;
use oteryn_dev_client::client_ui::arena::{self as panel, ArenaPanel, Intent};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::arena::{self as wire, ArenaAction, ArenaDisposition, ArenaState};

#[test]
fn f_w17_svargrond_refused_entry_preserves_gold_and_does_not_lease_a_pit() -> TestResult {
    svargrond_case(
        "f_w17_svargrond_refused_entry_preserves_gold_and_does_not_lease_a_pit",
        false,
    )
}

#[test]
fn f_w17_svargrond_client_pays_fights_and_claims_a_single_weapon() -> TestResult {
    svargrond_case(
        "f_w17_svargrond_client_pays_fights_and_claims_a_single_weapon",
        true,
    )
}

fn svargrond_case(name: &'static str, funded: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(funded).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Svargrond test thread panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(funded: bool) -> TestResult {
    run(async move |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "f_w17_svargrond", false, false).await?;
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
        let (bytes, pins) = arena_fixture::bundle(native)?;
        let world = arena_fixture::boot_world(&deps, native, &bytes, &pins)?;
        arena_fixture::runtime(&mut deps, active, &pin, &world)?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();

        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6, 17, 170])
                .ok_or("arena capability")?;
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(debug)?
            .ok_or("current arena fence")?;
        admitted.item_fence = Some(fence.item_fence());

        // TibiaWiki, Svargrond Arena: the Greenhorn fee is 1,000 gp.
        let coin = if funded {
            "oteryn:item.tibia.i3043"
        } else {
            "oteryn:item.tibia.i3035"
        };
        super::item_look_fixtures::seed_main_backpack(&harness, &[(coin, 2)]).await?;
        let mut client = ArenaPanel {
            selected: true,
            ..ArenaPanel::default()
        };
        if funded {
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
                        admitted.game_session_id,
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
            arena_fixture::equip_sword(&harness).await?;
            owner.admit_progression_session(&mut admitted).await;
            arena_fixture::train_character(&owner, admitted.game_session_id).await?;
            let build = owner
                .root
                .read_character_build_state(&authority, fence.character_id)
                .await?;
            {
                let runtime = deps.runtime.lock().await;
                assert!(owner.states.spell_states.lock().await.load_owned_build(
                    &runtime,
                    deps.actor,
                    admitted.game_session_id,
                    &build,
                ));
            }
            return finish_greenhorn(&mut owner, &mut admitted, &mut client, &harness, deps.actor)
                .await;
        }

        let before = owner
            .root
            .read_character_backpack(&authority, fence.character_id)
            .await?;
        assert!(before.is_some());
        let position = deps
            .runtime
            .lock()
            .await
            .read_actor_position(deps.actor)
            .map_err(debug)?;
        // Crystal 201189f8 data-global/lib/quests/svargrond_arena.lua:193-205:
        // a spectator in the first pit blocks entry before gold is checked.
        let spectator_session = crate::foundation::GameSessionId::decode(&id(83)).map_err(debug)?;
        let spectator = {
            let mut runtime = deps.runtime.lock().await;
            let reservation = runtime
                .reserve_fresh_session(spectator_session)
                .map_err(debug)?;
            let spectator = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .initialize_first_entry_position(spectator)
                .map_err(debug)?;
            let at = runtime.read_actor_position(spectator).map_err(debug)?;
            runtime
                .relocate_arena_player(
                    spectator,
                    spectator_session,
                    at,
                    crate::foundation::MovementLocalPosition {
                        x: 32210,
                        y: 31098,
                        floor: 7,
                    },
                )
                .map_err(debug)?;
            spectator
        };
        let busy = client_command(&owner, &mut admitted, &mut client, ArenaAction::Enter).await?;
        assert_eq!(
            (busy.disposition, busy.state),
            (ArenaDisposition::Busy, ArenaState::default())
        );
        deps.runtime
            .lock()
            .await
            .remove_terminal_session(spectator_session, spectator)
            .map_err(debug)?;

        // The old ExactActorRef no longer identifies a live player slot.
        let mut stale = admitted;
        stale.runtime_actor = Some(spectator);
        let entry = wire::encode_match_request(ArenaAction::Enter).map_err(debug)?;
        assert!(
            owner
                .arena_match_command(stale, admitted.continuity.next_command_id, &entry)
                .await
                .is_none()
        );

        // Claim opcode with an out-of-range rank. The route rejects malformed selectors.
        let command_id = admitted.continuity.next_command_id;
        let (status, payload) = super::guild_wire_fixtures::exchange(
            &owner,
            &mut admitted,
            command_id,
            wire::COMMAND_TYPE_ARENA_MATCH,
            &[8, 5, 16, 4, 24, 3, 32, 1],
        )
        .await?;
        assert_eq!(status, CommandStatus::Rejected);
        assert!(payload.is_empty());

        client_command(&owner, &mut admitted, &mut client, ArenaAction::Enter).await?;
        assert_eq!(
            client.result,
            Some(wire::ArenaResult {
                disposition: ArenaDisposition::InsufficientGold,
                state: ArenaState::default(),
            })
        );
        assert!(client.pending.is_none());
        assert!(panel::panel_text(&client).contains("Insufficient gold"));

        let counts: (i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_item_fee_burns WHERE character_id=encode($1,'hex')::uuid),
                    (SELECT count(*) FROM game_svargrond_pit_leases WHERE character_id=encode($1,'hex')::uuid),
                    (SELECT count(*) FROM game_reward_claims WHERE character_id=encode($1,'hex')::uuid)",
        ).bind(id(41).as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!(counts, (0, 0, 0));
        assert_eq!(
            owner
                .root
                .read_character_backpack(&authority, fence.character_id)
                .await?,
            before
        );
        let runtime = deps.runtime.lock().await;
        assert_eq!(
            runtime.read_actor_position(deps.actor).map_err(debug)?,
            position
        );
        assert!(runtime.visible_entities().creatures.is_empty());
        Ok(())
    })
}

async fn client_command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    client: &mut ArenaPanel,
    action: ArenaAction,
) -> TestResult<wire::ArenaResult> {
    let request = panel::request(client, Intent::Action(action)).ok_or("client arena intent")?;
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
        recording.last().ok_or("recorded arena reply")?,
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
    assert_eq!(recorded.status, CommandStatus::Accepted);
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
        .result
        .ok_or_else(|| "decoded Svargrond reply missing".into())
}

async fn finish_greenhorn(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    client: &mut ArenaPanel,
    harness: &Harness,
    actor: crate::foundation::ExactActorRef,
) -> TestResult {
    let entry_id = admitted.continuity.next_command_id;
    let entered = client_command(owner, admitted, client, ArenaAction::Enter).await?;
    assert_eq!(entered.disposition, ArenaDisposition::Applied);
    assert_eq!(
        (
            entered.state.active_rank,
            entered.state.pit,
            entered.state.phase
        ),
        (1, 1, 1)
    );
    assert_eq!(entered.state.remaining_seconds, 360);

    let entry_payload = wire::encode_match_request(ArenaAction::Enter).map_err(debug)?;
    let replay = owner
        .arena_match_command(*admitted, entry_id, &entry_payload)
        .await
        .ok_or("paid entry replay")?;
    assert_eq!(wire::decode_match_result(&replay).map_err(debug)?, entered);

    for pit in 1..=10 {
        let target = {
            let runtime = owner.runtime.lock().await;
            runtime
                .visible_entities()
                .creatures
                .iter()
                .find(|creature| runtime.contains_live_creature(creature.actor))
                .ok_or("live Greenhorn opponent")?
                .actor
        };
        arena_fixture::fight(owner, admitted, actor, target).await?;
        owner.clock_origin -= std::time::Duration::from_secs(3);
        owner.drain_monster_melee().await;
        let won = client_command(owner, admitted, client, ArenaAction::Status).await?;
        assert_eq!(won.disposition, ArenaDisposition::Applied);
        assert_eq!((won.state.pit, won.state.phase), (pit, 2), "pit {pit}");
        let advanced = client_command(owner, admitted, client, ArenaAction::Advance).await?;
        assert_eq!(advanced.disposition, ArenaDisposition::Applied, "pit {pit}");
        if pit < 10 {
            assert_eq!((advanced.state.pit, advanced.state.phase), (pit + 1, 1));
        } else {
            assert_eq!(
                (
                    advanced.state.pit,
                    advanced.state.phase,
                    advanced.state.completed_rank
                ),
                (0, 3, 1)
            );
        }
    }

    let locked = client_command(
        owner,
        admitted,
        client,
        ArenaAction::ClaimReward {
            rank: 2,
            category: 3,
            choice: 1,
        },
    )
    .await?;
    assert_eq!(locked.disposition, ArenaDisposition::WrongState);
    assert_eq!(locked.state.claimed_masks, [0; 3]);
    let claim = ArenaAction::ClaimReward {
        rank: 1,
        category: 3,
        choice: 1,
    };
    let claim_id = admitted.continuity.next_command_id;
    let reward = client_command(owner, admitted, client, claim).await?;
    assert_eq!(reward.disposition, ArenaDisposition::Applied);
    assert_eq!(reward.state.claimed_masks, [4, 0, 0]);
    let repeat = client_command(owner, admitted, client, claim).await?;
    assert_eq!(repeat.disposition, ArenaDisposition::AlreadyClaimed);
    assert_eq!(repeat.state.claimed_masks, [4, 0, 0]);

    assert!(panel::panel_text(client).contains("Weapon: claimed"));

    let claim_payload = wire::encode_match_request(claim).map_err(debug)?;
    let (status, replayed_claim) = super::guild_wire_fixtures::exchange(
        owner,
        admitted,
        claim_id,
        wire::COMMAND_TYPE_ARENA_MATCH,
        &claim_payload,
    )
    .await?;
    assert_eq!(status, CommandStatus::DuplicateReplay);
    assert_eq!(
        wire::decode_match_result(&replayed_claim).map_err(debug)?,
        reward
    );

    // TibiaWiki, The Arena / Greenhorn Rewards: 1,000 gp and one weapon choice.
    let records: (Vec<i64>, i64, i64, i64) = sqlx::query_as(
        "SELECT ARRAY(SELECT fee_gold_units FROM game_item_fee_burns WHERE cause_kind=17),
                (SELECT count(*) FROM game_arena_victories),
                (SELECT count(*) FROM game_reward_claims
                 WHERE claim_production_key='oteryn:reward.svargrond-arena.1.3'),
                (SELECT count(*) FROM game_item_instances
                 WHERE definition_production_key='oteryn:item.tibia.i7392' AND lifecycle=1)",
    )
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(records, (vec![1000], 10, 1, 1));
    Ok(())
}
