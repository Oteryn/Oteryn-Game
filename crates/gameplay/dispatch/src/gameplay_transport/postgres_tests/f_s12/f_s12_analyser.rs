use super::super::appearance_change_postgres_fixtures::observer_visibility_tests as observer;
use super::super::death_ml_loss_composed_fixtures::production_generation_with_pin;
use super::super::fixture::{Harness, debug, id, run};
use super::super::party_membership_fixtures::{Step, roundtrip};
use super::super::store_fixtures::serve;
use super::super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, CharacterId, CharacterLease, CommandStatus, WorldId};
use crate::gameplay_transport::{
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::FirstEntryOutcome,
};
use oteryn_protocol_oteryn::{
    analyser::CAPABILITY_ANALYSER_V1,
    analyser_catalogue::{self as wire, ItemInfo},
};

#[test]
fn analyser_lookup_preserves_item_order_and_refuses_an_unavailable_reference() -> TestResult {
    run_case(
        "analyser_lookup_preserves_item_order_and_refuses_an_unavailable_reference",
        false,
    )
}

#[test]
fn repeated_party_analyser_reset_advances_the_committed_interval_once() -> TestResult {
    run_case(
        "repeated_party_analyser_reset_advances_the_committed_interval_once",
        true,
    )
}

fn run_case(name: &'static str, reset: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(reset).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "analyser lookup scenario panicked")??;
    println!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(reset: bool) -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "f_s12_analyser", true, false).await?;
        prepare_current_session(&harness).await?;
        if reset {
            harness.seed_pvp_target().await?;
            observer::admit(&harness).await?;
        }
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = production_generation_with_pin(world, "content-1")?;
        let active = controller.active().ok_or("active generation")?;
        let native = active.native_gameplay().ok_or("native content")?;
        let room = pin.qualified_room();
        let start = room.entry_start();
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            room.map_revision_digest(),
            (start.x, start.y, start.floor),
        );
        let deps =
            Dependencies::with_content(channel_pin, room.clone(), native.spell_book().clone())?;
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(active);
        deps.initialize(&owner).await;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|_| "analyser actor fence")?
            .ok_or("missing analyser actor fence")?
            .item_fence();
        admitted.item_fence = Some(fence);
        {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    deps.actor,
                    admitted.game_session_id,
                    CharacterLease::new(
                        CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                        fence.character_lease_generation,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
        }
        if reset {
            check_reset(&harness, &deps, &owner, admitted).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[6, CAPABILITY_ANALYSER_V1],
        )
        .ok_or("analyser selection")?;
        let index = native.item_index().ok_or("item index")?;
        let gold = index
            .definition_ref("Item", "oteryn:item.tibia.i3031", "definition-r1")
            .ok_or("gold coin")?
            .get();
        let platinum = index
            .definition_ref("Item", "oteryn:item.tibia.i3035", "definition-r1")
            .ok_or("platinum coin")?
            .get();
        let command = wire::COMMAND_TYPE_ANALYSER_ITEM_QUERY;
        let replies = serve(
            &owner,
            &mut admitted,
            &[
                (command, wire::encode_request(&[platinum, gold])?),
                (command, wire::encode_request(&[gold, u32::MAX])?),
            ],
        )
        .await?;
        let [(accepted, bytes), (rejected, empty)] = replies.as_slice() else {
            return Err(format!("expected two analyser replies, got {replies:?}").into());
        };
        assert_eq!(*accepted, CommandStatus::Accepted);
        // TibiaWiki, "Platinum Coin" and "Gold Coin", pin the readable names
        // and exchange rate in gold. The item references come from the active pin.
        assert_eq!(
            wire::decode_reply(bytes)?,
            [
                ItemInfo {
                    item_type: platinum,
                    name: "platinum coin".into(),
                    coin_worth: 100
                },
                ItemInfo {
                    item_type: gold,
                    name: "gold coin".into(),
                    coin_worth: 1
                },
            ]
        );
        assert_eq!(
            (*rejected, empty.as_slice()),
            (CommandStatus::Rejected, &[][..])
        );
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

async fn check_reset(
    harness: &Harness,
    deps: &Dependencies,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut leader: crate::gameplay_transport::connection::AdmittedSession,
) -> TestResult {
    use crate::foundation::{GameSessionId, MessageType, decode_wire_envelope};
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::{
        ClientCommandValue, analyser::AnalyserFact, analyser_party as hunt, decode_command_result,
        encode_client_command, party::PartyDisposition, world_spatial_entities::EntityRef,
    };
    use std::time::Duration;
    use tokio::io::AsyncWriteExt;

    let caps = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[
            6,
            CAPABILITY_ANALYSER_V1,
            42,
            hunt::CAPABILITY_ANALYSER_PARTY_INTERVAL_V1,
        ],
    )
    .ok_or("party analyser selection")?;
    leader.continuity.selected_capabilities = caps;
    let actor = observer::initialize(deps, owner).await?;
    let session = GameSessionId::decode(&id(110)).map_err(debug)?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "party member fence")?
        .ok_or("missing party member fence")?
        .item_fence();
    let mut member = leader;
    member.runtime_actor = Some(actor);
    member.game_session_id = session;
    member.item_fence = Some(fence);
    member.controller = None;
    let target = owner
        .runtime
        .lock()
        .await
        .visible_entities()
        .players
        .into_iter()
        .find(|visible| visible.actor == actor)
        .ok_or("visible party member")?;
    let invited = roundtrip(
        owner,
        &mut leader,
        &[Step::Invite(EntityRef {
            identity: actor.placement_identity(),
            generation: target.generation,
        })],
    )
    .await?;
    assert_eq!(invited[0].disposition, PartyDisposition::Ok);
    let joined = roundtrip(owner, &mut member, &[Step::Query, Step::Accept]).await?;
    assert_eq!(joined[1].disposition, PartyDisposition::Ok);

    let (mut server, mut client) = tokio::io::duplex(1 << 16);
    let driving = async {
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        owner.states.analyser.push(
            deps.actor,
            leader.game_session_id,
            AnalyserFact::Kill { race: None },
        );
        let generation = leader.continuity.connection_generation;
        let command_id = leader.continuity.next_command_id;
        let mut outcomes = Vec::new();
        for (ordinal, command_type) in [
            (command_id, hunt::COMMAND_TYPE_ANALYSER_PARTY_INTERVAL),
            (command_id + 1, hunt::COMMAND_TYPE_ANALYSER_PARTY_RESET),
            (command_id + 1, hunt::COMMAND_TYPE_ANALYSER_PARTY_RESET),
        ] {
            write_frame(
                &mut client,
                &encode_client_command(
                    generation,
                    &ClientCommandValue {
                        command_id: ordinal,
                        command_type,
                        payload: &[],
                    },
                )?,
            )
            .await?;
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload())?;
                    assert_eq!(result.command_id, ordinal);
                    outcomes.push((result.status, result.payload.to_vec()));
                    break;
                }
            }
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(outcomes)
    };
    let (ended, outcomes) = tokio::time::timeout(
        Duration::from_secs(30),
        super::super::fixture::join_two(
            serve_admitted(&mut server, leader, owner, IDLE_LIVENESS),
            driving,
        ),
    )
    .await?;
    assert!(matches!(ended, ConnectionEnd::AdmittedThenDisconnected(_)));
    let outcomes = outcomes?;
    let [
        (before_status, before),
        (reset_status, reset),
        (replay_status, replay),
    ] = outcomes.as_slice()
    else {
        return Err(format!("missing party analyser replies: {outcomes:?}").into());
    };
    assert_eq!(
        (*before_status, *reset_status, *replay_status),
        (
            CommandStatus::Accepted,
            CommandStatus::Accepted,
            CommandStatus::DuplicateReplay
        )
    );
    assert_eq!(reset, replay);
    let before = hunt::HuntInterval::decode(before)?;
    let reset = hunt::HuntInterval::decode(reset)?;
    // Crystal 201189f8 src/creatures/players/grouping/party.cpp:908-911
    // restarts the timer, clears measurements, and then publishes the interval.
    assert_eq!(before.number, 0);
    assert_eq!(before.members.iter().map(|row| row.kills).sum::<u64>(), 1);
    assert_eq!(reset.number, 1);
    assert_eq!(reset.members.len(), 2);
    assert!(
        reset
            .members
            .iter()
            .all(|row| row.available && row.kills == 0)
    );
    let interval: i64 = sqlx::query_scalar(
        "SELECT hunt_interval FROM game_parties WHERE leader_character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(interval, 1);
    Ok(())
}
