//! E04: inspect and exchange actual starter items, then join again as both characters.
use super::{
    Dependencies, TestResult, fixture::Harness, full_world_support::relogin_into,
    prepare_current_session,
};
use crate::bestiary_postgres_harness::{
    CHANNEL, WORLD, configured_admin, context, debug, id, runtime,
};
use crate::domain::progression::{FiniteProgressionPolicy, LevelThreshold};
use crate::durability::DurabilityRoot;
use crate::durability::character_progression::{
    CurrentCharacterGameplayFence, ProgressionInitializationRequest,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::starter_grant::{StarterGrantOutcome, StartingLoadout};
use crate::foundation::{ChannelId, ChannelRuntimeV1, GameSessionId, WorldId};
use crate::gameplay_transport::{
    AdmissionRetryBudget, ComposedFreshAdmission, SeamRooms,
    capabilities::SelectedCapabilities,
    composed_test_owner::ComposedTestOwner,
    connection::{
        AdmittedSession, ConnectionEnd, ControllerBinding, FirstEntryOutcome,
        FreshAdmissionAuthority, IDLE_LIVENESS, SessionContinuity, serve_admitted,
    },
    item_ref_admission::NativeItemWeights,
    tcp_tls::{read_frame, write_frame},
};
use crate::world_party_runtime_postgres_cases::committed_fresh_player_with_operation;
use oteryn_dev_client::{
    e04::{self, Inventory, Recording, Transcript},
    native_session as client,
};
use oteryn_protocol_oteryn::{
    MessageType, ServerAcceptedValue, decode_wire_envelope, encode_server_accepted,
};
use oteryn_simulation_determinism::{ExactI64, RoundingMode};
use std::time::Duration;
use tokio::{io::DuplexStream, sync::Mutex};

type Current =
    crate::foundation::GameSessionAuthoritySnapshot<crate::foundation::AuthenticatedTransportRefV1>;
type Client = client::Session<Recording<DuplexStream>>;

const FIRST_ACCOUNT: u8 = 40;
const SECOND_ACCOUNT: u8 = 63;

#[test]
fn player_trade_e04_look_swap_and_both_fresh_inventories() -> TestResult {
    run(false)
}

#[test]
fn player_trade_e04_recorded_logout_race_and_fresh_custody() -> TestResult {
    run(true)
}

fn run(race: bool) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            runtime()
                .map_err(debug)?
                .block_on(async move {
                    let h =
                        Harness::create_with_admission_seed(admin, "e04_trade_relog", false, false)
                            .await
                            .map_err(debug)?;
                    eprintln!("POSTGRES_DATABASE_STARTED e04_trade_relog");
                    let result = tokio::time::timeout(Duration::from_secs(120), journey(&h, race))
                        .await
                        .map_err(debug)
                        .and_then(|result| result.map_err(debug));
                    h.cleanup().await.map_err(debug)?;
                    result?;
                    eprintln!("POSTGRES_CASE_COMPLETED e04_trade_relog");
                    Ok::<_, Box<dyn std::error::Error>>(())
                })
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "E04 PostgreSQL thread panicked")??;
    Ok(())
}

async fn journey(h: &Harness, race: bool) -> TestResult {
    // Both fixture grants must bind the same published Runtime/World policy.
    let first_request = prepare_current_session(h).await?;
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let first = store
        .current_session(GameSessionId::decode(&id(50)).map_err(debug)?)
        .await?;
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let players = crate::world_party_runtime_postgres_cases::FreshPlayerOwners {
        root: h.root.clone(),
        recovery: &h.recovery,
        node: h.node.clone(),
    };
    let (second, second_op) =
        committed_fresh_player_with_operation(&players, 60, SECOND_ACCOUNT, 70, now).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let channel = ChannelId::decode(&id(CHANNEL)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_source(
            world,
            "content-1",
            Some(include_bytes!(
                "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
            )),
        )?;
    let active = controller.active().ok_or("active content")?;
    let native = active.native_gameplay().ok_or("native content")?;
    let index = native.item_index().ok_or("item index")?;
    let frame_digest = pin.frame_binding().digest();
    let room = pin.qualified_room().clone();
    let (pin, _, _, _) = pin.into_channel_parts();
    let deps = Dependencies::with_content(
        pin.clone(),
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let runtime = Mutex::new(
        ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            h.node.fact().node_id(),
            h.node.fact().registration_revision(),
            1,
            1,
            "runtime-scope-assignment:1",
            5,
            pin,
        )
        .map_err(debug)?,
    );
    let mut owner = ComposedTestOwner {
        root: &h.root,
        character: &authority,
        holder: &h.node,
        evidence: &deps.evidence,
        world_id: world,
        channel_id: channel,
        required_capabilities: crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
            &[], first.current_runtime_scope(), 1, "policy-1",
            crate::gameplay_transport::world_required_capabilities::offered_for_scope(false, Some(active)),
        ).map_err(debug)?,
        runtime: &runtime,
        room: &deps.room,
        door: &deps.door,
        spells: &deps.spells,
        achievements: &deps.achievements,
        imported_charms: &deps.charms,
    }.build();
    owner.active_generation = Some(active);
    owner.rooms = SeamRooms::new(Some(&deps.room), Some(&deps.room));
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(WORLD).as_slice()).bind(id(CHANNEL).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(WORLD).as_slice()).bind(id(CHANNEL).as_slice())
        .bind(active.identity().server_artifact_digest().as_slice())
        .bind(active.identity().client_artifact_digest().as_slice())
        .bind(frame_digest.as_slice()).execute(&h.pool).await?;
    let budget = AdmissionRetryBudget::for_root(&first.current_game_session_id(), &h.root);
    assert!(
        budget
            .retry_until(async || owner.ensure_source_map_initialized().await)
            .await
    );

    let refs = |id| {
        let key = format!("oteryn:item.tibia.i{id}");
        index
            .definition_ref("Item", &key, index.revision(&key)?)
            .map(std::num::NonZeroU32::get)
    };
    let rope = refs(3003).ok_or("authored rope ref")?;
    let mut carried = [rope, 0];
    let mut before = [Inventory::new(), Inventory::new()];
    for (side, (current, op)) in [(first, first_request.operation()), (second, &second_op)]
        .into_iter()
        .enumerate()
    {
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
        let context = context();
        h.root
            .initialize_character_progression(
                &authority,
                &h.node,
                CurrentCharacterGameplayFence {
                    character_id: fence.character_id,
                    game_session_id: fence.game_session_id,
                    connection_generation: fence.connection_generation,
                    character_lease_generation: fence.character_lease_generation,
                    runtime_scope: fence.runtime_scope,
                    scope_ownership_generation: fence.scope_ownership_generation,
                    expected_character_revision: crate::domain::CharacterRevision::new(1)
                        .map_err(debug)?,
                },
                ProgressionInitializationRequest {
                    context: context.clone(),
                    policy_revision: "policy-1".into(),
                    reward_revision: "reward-1".into(),
                    policy: FiniteProgressionPolicy {
                        context,
                        policy_revision: "policy-1".into(),
                        reward_revision: "reward-1".into(),
                        death_policy_revision: "death-1".into(),
                        declared_difference_revision: "declaration-1".into(),
                        thresholds: [
                            LevelThreshold {
                                level: 1,
                                minimum_experience: ExactI64::new(0),
                            },
                            LevelThreshold {
                                level: 2,
                                minimum_experience: ExactI64::new(100),
                            },
                        ],
                        terminal_exclusive_experience: ExactI64::new(200),
                        death_loss_numerator: 1,
                        death_loss_denominator: 10,
                        death_loss_rounding: RoundingMode::Floor,
                    },
                },
            )
            .await
            .map_err(debug)?;
        let build = h
            .root
            .read_character_build_state(&authority, fence.character_id)
            .await?;
        let loadout = StartingLoadout::resolve(build.vocation(), |id| {
            let key = format!("oteryn:item.tibia.i{id}");
            crate::gameplay_transport::item_look::typed_definition(
                index,
                index.definition_ref("Item", &key, index.revision(&key)?)?,
            )
        })
        .ok_or("authored starter loadout")?;
        let mut rows = vec![[10, refs(2854).ok_or("authored backpack ref")?, 1, 0]];
        // This room negotiates capability 4. Equipped slots are only on the
        // wire in a bundle World with capability 12, as in the node row.
        for (definition, count, _) in loadout.items.iter().filter(|(_, _, slot)| *slot == 0) {
            let reference = index
                .definition_ref("Item", &definition.production_key, &definition.revision_ref)
                .ok_or("starter definition ref")?
                .get();
            rows.push([0, reference, *count, 0]);
        }
        if side == 1 {
            carried[1] = [3457, 5710]
                .into_iter()
                .filter_map(refs)
                .find(|reference| rows.contains(&[0, *reference, 1, 0]))
                .ok_or("authored starter shovel")?;
        }
        rows.sort_unstable();
        before[side] = rows;
        h.root
            .initialize_admission_equipment(
                &authority,
                &h.node,
                &fence,
                active.identity().server_artifact_digest(),
                op,
            )
            .await
            .map_err(debug)?;
        let outcome = h
            .root
            .grant_starting_loadout(
                &authority,
                &h.node,
                &fence,
                &NativeItemWeights(native),
                &loadout,
            )
            .await?;
        assert!(
            matches!(outcome, StarterGrantOutcome::Minted(_)),
            "{outcome:?}"
        );
    }
    let first_admitted = place(&owner, first, FIRST_ACCOUNT).await?;
    let second_admitted = place(&owner, second, SECOND_ACCOUNT).await?;
    let transcripts: [Transcript; 4] = Default::default();
    let (serve_a, a) = connection(&owner, first_admitted, first, transcripts[0].clone());
    let (serve_b, b) = connection(&owner, second_admitted, second, transcripts[1].clone());
    let (end_a, end_b, (expected, receipts)) = tokio::try_join!(serve_a, serve_b, async {
        let mut a = a.await?;
        let mut b = b.await?;
        e04::trade(&mut a, &mut b, carried, &before, race).await
    })?;
    for end in [end_a, end_b] {
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)),
            "{end:?}"
        );
    }

    let [expected_a, expected_b] = expected;
    for (side, (previous, account, successor, expected)) in [
        (first, FIRST_ACCOUNT, 110, expected_a),
        (second, SECOND_ACCOUNT, 111, expected_b),
    ]
    .into_iter()
    .enumerate()
    {
        let character = *previous.commit().character_id().as_bytes();
        let (session, _) = relogin_into(h, character, id(account), id(successor), None)
            .await
            .map_err(|error| format!("E04 fresh admission for account {account}: {error}"))?;
        assert_ne!(session, previous.current_game_session_id());
        let current = store.current_session(session).await?;
        assert!(
            current.current_character_lease().generation()
                > previous.current_character_lease().generation()
        );
        let admitted = place(&owner, current, account).await?;
        let (serve, join) = connection(&owner, admitted, current, transcripts[side + 2].clone());
        tokio::try_join!(serve, async {
            let fresh = join.await?;
            assert_eq!(fresh.join_snapshot().game_session_id, session);
            e04::fresh(&fresh, previous.current_game_session_id(), &expected)?;
            Ok::<_, Box<dyn std::error::Error>>(())
        })?;
    }
    let commits: i64 = sqlx::query_scalar("SELECT count(*) FROM game_player_trades")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(
        commits, receipts,
        "one durable receipt per completed reciprocal exchange"
    );
    if race && let Some(folder) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        e04::write_capture(
            std::path::Path::new(&folder),
            carried,
            &before,
            &transcripts,
        )?;
    }
    Ok(())
}

async fn place(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    current: Current,
    account: u8,
) -> TestResult<AdmittedSession> {
    let session = current.current_game_session_id();
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        actor
    };
    let mut admitted = AdmittedSession {
        game_session_id: session,
        world_id: owner.world_id,
        channel_id: owner.channel_id,
        runtime_actor: Some(actor),
        first_entry: FirstEntryOutcome::Positioned,
        controller: Some(ControllerBinding {
            account_id: id(account),
            transport: current.current_transport().ok_or("current transport")?,
        }),
        item_fence: crate::gameplay_transport::item_fence_of(current),
        continuity: SessionContinuity::FRESH,
    };
    owner.admit_loop_training(&mut admitted).await;
    assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 21, 60])
            .ok_or("trade capability negotiation")?;
    assert!(admitted.continuity.selected_capabilities.contains(60));
    Ok(admitted)
}

// Account admission is already committed by the authority harness. From the join
// snapshot onwards the production serve loop and native client own every frame.
fn connection<'a>(
    owner: &'a ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    current: Current,
    transcript: Transcript,
) -> (
    impl Future<Output = TestResult<ConnectionEnd>> + 'a,
    impl Future<Output = TestResult<Client>>,
) {
    let (mut server, stream) = tokio::io::duplex(1 << 20);
    // As at the listener: both connections are polled by one task, and the spell lane held by one
    // must not forbid the other to wait for the durability holder.
    let serve = DurabilityRoot::with_holder_owner(async move {
        let bytes = read_frame(&mut server).await?;
        assert_eq!(
            decode_wire_envelope(&bytes).map_err(debug)?.message_type(),
            MessageType::ClientBootstrap
        );
        let accepted = encode_server_accepted(&ServerAcceptedValue {
            game_session_id: admitted.game_session_id,
            world_id: admitted.world_id,
            channel_id: admitted.channel_id,
            connection_generation: admitted.continuity.connection_generation,
            current_server_sequence: admitted.continuity.server_sequence,
            next_command_id: admitted.continuity.next_command_id,
            schema_revision: 1,
            selected_capabilities: admitted.continuity.selected_capabilities.as_slice(),
        })
        .map_err(debug)?;
        write_frame(&mut server, &accepted).await?;
        Ok::<_, Box<dyn std::error::Error>>(
            serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await,
        )
    });
    let join = async move {
        Ok(Client::admit(
            Recording::new(stream, transcript),
            client::Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: current.commit().character_id(),
                admission_material: b"committed fixture admission",
                client_build_id: "e04-trade-relog",
                supported_capabilities: client::CLIENT_SUPPORTED_CAPABILITIES,
                deadline: Duration::from_secs(10),
            },
        )
        .await?)
    };
    (serve, join)
}
