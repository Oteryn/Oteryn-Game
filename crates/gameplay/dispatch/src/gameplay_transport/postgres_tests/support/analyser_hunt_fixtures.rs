use super::{TestResult, party_membership_fixtures::HuntCase};
use crate::gameplay_transport::{
    ComposedFreshAdmission, NpcTalkBook,
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{AdmittedSession, test_analyser_route},
    party_command::SessionPartyView,
};
use oteryn_protocol_oteryn::{
    ClientCommandView,
    analyser::{AnalyserFact, AnalyserItemCount},
    analyser_catalogue as catalogue, analyser_party as wire,
};
use std::{num::NonZeroU16, sync::Arc};

async fn request(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    command_type: u32,
    payload: &[u8],
) -> Option<Vec<u8>> {
    let command_id = player.continuity.next_command_id;
    player.continuity.next_command_id += 1;
    test_analyser_route(
        owner,
        player,
        ClientCommandView {
            command_id,
            command_type,
            payload,
        },
        &mut SessionPartyView::default(),
    )
    .await
}

pub(super) async fn check(
    h: &crate::bestiary_postgres_harness::Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    players: &mut [AdmittedSession],
    case: HuntCase,
) -> TestResult {
    let index = owner
        .active_generation
        .ok_or("generation")?
        .native_gameplay()
        .ok_or("native gameplay")?
        .item_index()
        .ok_or("index")?;
    for player in players.iter_mut() {
        player.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[6, 10, 42, 597, 598, 599],
        )
        .ok_or("analyser selection")?;
        owner
            .states
            .analyser
            .snapshot(
                player.runtime_actor.ok_or("player actor")?,
                player.game_session_id,
                player.continuity.connection_generation,
                Some(Arc::clone(index)),
            )
            .ok_or("analyser snapshot")?;
    }
    if matches!(
        case,
        HuntCase::InlineRecovery(_)
            | HuntCase::InlineResetRecovery
            | HuntCase::BusyValuation
            | HuntCase::BusySettingsFailure
            | HuntCase::BusyReset
    ) {
        return check_inline_recovery(h, owner, players, index, case).await;
    }
    let key = "oteryn:item.tibia.i3415";
    let item = index
        .definition_ref("Item", key, "definition-r1")
        .ok_or("item")?;
    let piece = index
        .definition_ref("Item", "oteryn:item.tibia.i3031", "definition-r1")
        .ok_or("currency")?;
    if matches!(case, HuntCase::NpcPrices) {
        let book = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(super::debug)?;
        owner
            .states
            .chat
            .install_npc_talk(Arc::new(NpcTalkBook::from_model(
                &book.service_model_for_project().map_err(super::debug)?,
            )));
        let payload = catalogue::encode_request(&[item.get(), piece.get()])?;
        let result = request(
            owner,
            &mut players[0],
            catalogue::COMMAND_TYPE_ANALYSER_NPC_PRICES,
            &payload,
        )
        .await
        .ok_or("NPC mean reply")?;
        // H.L., Shanar and The Lootmonger, and Nah Bob's quest shop quote, which the
        // catalogue includes regardless of character access.
        let mean = (150 + 180 + 2_000 + 2_000) / 4;
        assert_eq!(
            catalogue::decode_npc_prices(&result)?,
            [(item.get(), Some(mean)), (piece.get(), None)]
        );
        return Ok(());
    }

    for player in players.iter() {
        let actor = player.runtime_actor.ok_or("actor")?;
        owner.states.analyser.push(
            actor,
            player.game_session_id,
            AnalyserFact::Kill { race: None },
        );
        owner.states.analyser.push(
            actor,
            player.game_session_id,
            AnalyserFact::KillLoot {
                race: None,
                corpse_items: vec![AnalyserItemCount {
                    item_type: item,
                    count: NonZeroU16::new(2).ok_or("count")?,
                }],
                gold: 11,
            },
        );
        owner.states.analyser.push(
            actor,
            player.game_session_id,
            AnalyserFact::SupplyUsed(AnalyserItemCount {
                item_type: item,
                count: NonZeroU16::MIN,
            }),
        );
    }
    if matches!(
        case,
        HuntCase::ResetRecovery | HuntCase::ResetPendingRead | HuntCase::ResetLeaderExpiry
    ) {
        return check_reset_recovery(h, owner, players, index, case).await;
    }
    // Stale generation cannot change the party interval or the selected valuation.
    let mut stale = players[0];
    stale.continuity.connection_generation += 1;
    let (command, payload): (_, &[u8]) = if matches!(case, HuntCase::Reset) {
        (wire::COMMAND_TYPE_ANALYSER_PARTY_RESET, &[])
    } else {
        (wire::COMMAND_TYPE_ANALYSER_PARTY_VALUATION, &[1, 0, 0])
    };
    assert!(request(owner, &mut stale, command, payload).await.is_none());

    let initial = request(
        owner,
        &mut players[1],
        wire::COMMAND_TYPE_ANALYSER_PARTY_INTERVAL,
        &[],
    )
    .await
    .ok_or("initial interval")?;
    let initial = wire::HuntInterval::decode(&initial)?;
    assert_eq!(initial.number, 0);
    assert_eq!(initial.source, wire::ValuationSource::Market);
    assert!(
        initial
            .members
            .iter()
            .all(|row| row.available && row.kills == 1)
    );
    if matches!(case, HuntCase::Reset) {
        assert!(
            request(
                owner,
                &mut players[1],
                wire::COMMAND_TYPE_ANALYSER_PARTY_RESET,
                &[]
            )
            .await
            .is_none()
        );
        let reply = request(
            owner,
            &mut players[0],
            wire::COMMAND_TYPE_ANALYSER_PARTY_RESET,
            &[],
        )
        .await
        .ok_or("leader reset")?;
        let reset = wire::HuntInterval::decode(&reply)?;
        assert_eq!(reset.number, 1);
        assert!(
            reset.members.iter().all(|row| row.available
                && !row.incomplete
                && row.kills == 0
                && row.loot_value == 0)
        );
        let observer = players[1];
        owner.states.analyser.push(
            observer.runtime_actor.ok_or("observer")?,
            observer.game_session_id,
            AnalyserFact::Kill { race: None },
        );
        let reply = request(
            owner,
            &mut players[1],
            wire::COMMAND_TYPE_ANALYSER_PARTY_INTERVAL,
            &[],
        )
        .await
        .ok_or("member interval")?;
        let current = wire::HuntInterval::decode(&reply)?;
        assert_eq!(current.number, reset.number);
        assert_eq!(current.members.iter().map(|row| row.kills).sum::<u64>(), 1);
        // A durably connected member can be absent from this runtime's census.
        // Reset still advances the World interval for the available measurements.
        let remote = players[2];
        owner
            .runtime
            .lock()
            .await
            .remove_terminal_session(
                remote.game_session_id,
                remote.runtime_actor.ok_or("remote actor")?,
            )
            .map_err(super::debug)?;
        let reply = request(
            owner,
            &mut players[0],
            wire::COMMAND_TYPE_ANALYSER_PARTY_RESET,
            &[],
        )
        .await
        .ok_or("reset with a member outside this runtime")?;
        let next = wire::HuntInterval::decode(&reply)?;
        assert_eq!(next.number, 2);
        assert_eq!(next.members.iter().filter(|row| row.available).count(), 2);
        assert!(next.members.iter().all(|row| row.kills == 0));
        return Ok(());
    }

    let mut leader = vec![1];
    leader.extend(wire::encode_request(&[wire::Price {
        item: item.get(),
        loot: Some(20),
        supply: Some(30),
    }])?);
    assert!(
        request(
            owner,
            &mut players[1],
            wire::COMMAND_TYPE_ANALYSER_PARTY_VALUATION,
            &leader
        )
        .await
        .is_none()
    );
    let reply = request(
        owner,
        &mut players[0],
        wire::COMMAND_TYPE_ANALYSER_PARTY_VALUATION,
        &leader,
    )
    .await
    .ok_or("leader valuation")?;
    let valuation = wire::HuntInterval::decode(&reply)?;
    assert_eq!(valuation.source, wire::ValuationSource::Leader);
    assert_eq!(valuation.number, initial.number);
    assert!(
        valuation
            .members
            .iter()
            .all(|row| row.loot_value == 51 && row.supply_cost == 30)
    );

    // The existing market owner stores execution observations separately from current asking prices.
    // Retained projection data, following the market-details fixture. The
    // current settlement owner would require the corresponding value/item lines.
    let mut retained = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *retained)
        .await?;
    let world = players[0].world_id;
    let ids = [
        crate::bestiary_postgres_harness::id(60),
        crate::bestiary_postgres_harness::id(63),
        crate::bestiary_postgres_harness::id(90),
        crate::bestiary_postgres_harness::id(91),
    ];
    sqlx::query("INSERT INTO game_market_offers(offer_id,world_id,definition_key,definition_revision,side,account_id,character_id,piece_price,amount,remaining,created_at_us,expires_at_us,state,escrow_gold,held_credit_gold)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,'definition-r1',1,encode($4,'hex')::uuid,encode($5,'hex')::uuid,90,2,2,1,2592000000001,1,180,0)")
        .bind(ids[2].as_slice()).bind(world.as_bytes().as_slice()).bind(key).bind(ids[1].as_slice()).bind(ids[0].as_slice()).execute(&mut *retained).await?;
    sqlx::query("INSERT INTO game_market_settlements(transaction_id,offer_id,world_id,actor,account_id,kind,fee,escrow_delta,moved_units,occurred_at_us)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,encode($5,'hex')::uuid,2,0,0,1,floor(extract(epoch FROM clock_timestamp())*1000000)::bigint)")
        .bind(ids[3].as_slice()).bind(ids[2].as_slice()).bind(world.as_bytes().as_slice()).bind(ids[0].as_slice()).bind(ids[1].as_slice()).execute(&mut *retained).await?;
    sqlx::query("INSERT INTO game_market_history(transaction_id,character_id,offer_id,amount,price,occurred_at_us)
        SELECT transaction_id,actor,offer_id,1,40,occurred_at_us FROM game_market_settlements WHERE transaction_id=encode($1,'hex')::uuid")
        .bind(ids[3].as_slice()).execute(&mut *retained).await?;
    retained.commit().await?;
    let reply = request(
        owner,
        &mut players[0],
        wire::COMMAND_TYPE_ANALYSER_PARTY_VALUATION,
        &[0],
    )
    .await
    .ok_or("market valuation")?;
    let market = wire::HuntInterval::decode(&reply)?;
    assert_eq!(market.source, wire::ValuationSource::Market);
    assert_eq!(market.number, initial.number);
    assert!(
        market
            .members
            .iter()
            .all(|row| row.loot_value == 91 && row.supply_cost == 40)
    );
    let read = request(
        owner,
        &mut players[1],
        wire::COMMAND_TYPE_ANALYSER_PARTY_INTERVAL,
        &[],
    )
    .await
    .ok_or("member valuation")?;
    assert_eq!(
        wire::HuntInterval::decode(&read)?.source,
        wire::ValuationSource::Market
    );
    Ok(())
}

async fn check_inline_recovery(
    h: &crate::bestiary_postgres_harness::Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    players: &mut [AdmittedSession],
    index: &crate::content::item_ref::ItemDefinitionIndex,
    case: HuntCase,
) -> TestResult {
    use super::{
        daily_reward_fixtures::{results, serve},
        party_membership_fixtures::{Step, roundtrip},
    };
    use crate::gameplay_transport::party_command::{
        LOSE_PARTY_HUNT_COMMIT_ACK, party_member_handle,
    };
    use oteryn_protocol_oteryn::{CommandStatus, party::PartyDisposition};
    use std::cell::Cell;

    let [leader, _, member] = players else {
        return Err("party fixture players".into());
    };
    let reset = wire::COMMAND_TYPE_ANALYSER_PARTY_RESET;
    let valuation = match case {
        HuntCase::InlineRecovery(source) => Some(source),
        HuntCase::BusyValuation | HuntCase::BusySettingsFailure => {
            Some(wire::ValuationSource::Leader)
        }
        _ => None,
    };
    let (mutation, source) = if let Some(source) = valuation {
        let (_, frames) = serve(owner, leader, &[(reset, &[])]).await?;
        let replies = results(&frames)?;
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0].1, CommandStatus::Accepted);
        assert_eq!(wire::HuntInterval::decode(&replies[0].2)?.members.len(), 2);

        let joined = roundtrip(owner, member, &[Step::Query, Step::Accept]).await?;
        assert_eq!(joined[1].disposition, PartyDisposition::Ok);
        (wire::HuntRequest::Valuation(source, vec![]), source)
    } else {
        (wire::HuntRequest::Reset, wire::ValuationSource::Market)
    };
    let (kind, body) = mutation.encode()?;

    let command = leader.continuity.next_command_id;
    let leader_session = leader.game_session_id;
    let busy = matches!(
        case,
        HuntCase::BusyValuation | HuntCase::BusySettingsFailure | HuntCase::BusyReset
    );
    let loot = 37;
    let mutation_frames = [(kind, body.as_slice())];
    let mutation_run = Box::pin(LOSE_PARTY_HUNT_COMMIT_ACK.scope(Cell::new(true), async {
        let reply = serve(owner, leader, &mutation_frames).await?;
        assert!(!LOSE_PARTY_HUNT_COMMIT_ACK.with(Cell::get));
        Ok::<_, Box<dyn std::error::Error>>(reply)
    }));
    let (_, frames) = if busy {
        use crate::gameplay_transport::party_command::PARTY_HUNT_BUSY_RETRY;
        use std::cell::RefCell;
        let (busy, waiting) = tokio::sync::oneshot::channel();
        let (resume, resumed) = tokio::sync::oneshot::channel();
        let disrupt = async {
            waiting.await?;
            let stored: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_world_party_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric",
            )
            .bind(leader_session.as_bytes().as_slice())
            .bind(command.to_string())
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(stored, 1, "mutation committed before the busy retry");
            match case {
                HuntCase::BusyValuation => {
                    publish_member_loot(owner, *member, index, loot).await?;
                }
                HuntCase::BusySettingsFailure => {
                    sqlx::query("ALTER TABLE game_parties RENAME COLUMN hunt_leader_prices TO unavailable_prices")
                        .execute(&h.pool).await?;
                }
                HuntCase::BusyReset => {
                    assert_eq!(
                        owner
                            .states
                            .analyser
                            .hunt_reset_pending(member.game_session_id),
                        Some(true)
                    );
                    sqlx::query("ALTER TABLE game_world_party_receipts RENAME COLUMN receipt_id TO unavailable_receipt_id")
                        .execute(&h.pool).await?;
                }
                _ => return Err("expected busy scenario".into()),
            }
            resume.send(()).map_err(|()| "busy retry ended early")?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (reply, disruption) = tokio::time::timeout(std::time::Duration::from_secs(15), async {
            tokio::join!(
                PARTY_HUNT_BUSY_RETRY.scope(RefCell::new(Some((busy, resumed))), mutation_run),
                disrupt,
            )
        })
        .await?;
        disruption?;
        reply?
    } else {
        mutation_run.await?
    };
    if matches!(case, HuntCase::BusySettingsFailure | HuntCase::BusyReset) {
        let reference = crate::foundation::CommandRef::new(
            leader_session,
            crate::foundation::CommandId::new(command).map_err(super::debug)?,
        );
        assert!(
            results(&frames)?.is_empty(),
            "installation failure published Accepted"
        );
        assert!(
            !owner
                .states
                .command_ingress
                .original_terminalized(reference),
            "installation failure saved a reply"
        );
        assert!(
            owner.states.command_ingress.reconcilable(reference),
            "installation failure lost the retryable ordinal"
        );
        if matches!(case, HuntCase::BusySettingsFailure) {
            return Ok(());
        }
        assert_eq!(
            owner
                .states
                .analyser
                .hunt_reset_pending(member.game_session_id),
            Some(true)
        );
        sqlx::query("ALTER TABLE game_world_party_receipts RENAME COLUMN unavailable_receipt_id TO receipt_id")
            .execute(&h.pool).await?;
        let payload = test_analyser_route(
            owner,
            leader,
            ClientCommandView {
                command_id: command,
                command_type: kind,
                payload: &body,
            },
            &mut SessionPartyView::default(),
        )
        .await
        .ok_or("retried reset Accepted reply")?;
        assert_eq!(wire::HuntInterval::decode(&payload)?.number, 1);
        assert_eq!(
            owner
                .states
                .analyser
                .hunt_reset_pending(member.game_session_id),
            Some(false),
            "retried reset promoted before Accepted"
        );
        return Ok(());
    }
    let replies = results(&frames)?;
    assert_eq!(replies.len(), 1);
    assert_eq!(
        (replies[0].0, replies[0].1),
        (command, CommandStatus::Accepted)
    );
    let recovered = wire::HuntInterval::decode(&replies[0].2)?;
    assert_eq!((recovered.number, recovered.source), (1, source));
    assert_eq!(recovered.members.len(), 3);
    assert_eq!(
        owner
            .states
            .analyser
            .hunt_reset_pending(member.game_session_id),
        Some(false),
        "the recovered reset must settle before the reply"
    );

    if !busy {
        owner.states.analyser.push(
            member.runtime_actor.ok_or("member actor")?,
            member.game_session_id,
            AnalyserFact::KillLoot {
                race: None,
                corpse_items: vec![],
                gold: u64::from(loot),
            },
        );
    }
    let (_, frames) = serve(
        owner,
        leader,
        &[(wire::COMMAND_TYPE_ANALYSER_PARTY_INTERVAL, &[])],
    )
    .await?;
    let replies = results(&frames)?;
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].1, CommandStatus::Accepted);
    let interval = wire::HuntInterval::decode(&replies[0].2)?;
    assert_eq!((interval.number, interval.source), (1, source));
    let character = member.item_fence.ok_or("member fence")?.character_id;
    let handle = party_member_handle(*leader, *character.as_bytes()).ok_or("member handle")?;
    let row = interval
        .members
        .iter()
        .find(|row| row.handle == handle)
        .ok_or("member totals")?;
    assert!(row.available);
    assert_eq!(
        row.loot_value,
        u64::from(loot),
        "the shared interval must include the member's loot"
    );
    Ok(())
}

async fn check_reset_recovery(
    h: &crate::bestiary_postgres_harness::Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    players: &mut [AdmittedSession],
    index: &crate::content::item_ref::ItemDefinitionIndex,
    case: HuntCase,
) -> TestResult {
    use super::admitted_wire_fixtures::drive;
    use oteryn_protocol_oteryn::CommandStatus;

    let [leader, member, ..] = players else {
        return Err("party fixture players".into());
    };
    let observer = *member;
    if matches!(case, HuntCase::ResetRecovery) {
        return check_reset(h, owner, leader, observer, index, case, None).await;
    }
    drive(owner, member, async |peer| {
        // The member's snapshot must precede the reset and the member stays connected.
        let (status, initial) = peer
            .send_result(peer.next, wire::COMMAND_TYPE_ANALYSER_PARTY_INTERVAL, &[])
            .await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(wire::HuntInterval::decode(&initial)?.number, 0);
        check_reset(h, owner, leader, observer, index, case, Some(peer)).await
    })
    .await
}

async fn check_reset(
    h: &crate::bestiary_postgres_harness::Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    leader: &mut AdmittedSession,
    member: AdmittedSession,
    index: &crate::content::item_ref::ItemDefinitionIndex,
    case: HuntCase,
    peer: Option<&mut super::admitted_wire_fixtures::Peer>,
) -> TestResult {
    use super::daily_reward_fixtures::{results, serve, serve_from};
    use crate::gameplay_transport::party_command::{
        FAIL_PARTY_HUNT_INLINE_RECEIPT_READ, LOSE_PARTY_HUNT_COMMIT_ACK, party_member_handle,
    };
    use oteryn_protocol_oteryn::CommandStatus;
    use std::cell::Cell;

    let reset = [(wire::COMMAND_TYPE_ANALYSER_PARTY_RESET, &[][..])];
    let (_, frames) = serve(owner, leader, &reset).await?;
    let initial = results(&frames)?;
    assert_eq!(initial.len(), 1);
    assert_eq!(initial[0].1, CommandStatus::Accepted);
    assert_eq!(wire::HuntInterval::decode(&initial[0].2)?.number, 1);

    let actor = member.runtime_actor.ok_or("connected member actor")?;
    let session = member.game_session_id;
    owner.states.analyser.push(
        actor,
        session,
        AnalyserFact::KillLoot {
            race: None,
            corpse_items: vec![],
            gold: 11,
        },
    );

    let command = leader.continuity.next_command_id;
    let (_, frames) = LOSE_PARTY_HUNT_COMMIT_ACK
        .scope(
            Cell::new(true),
            FAIL_PARTY_HUNT_INLINE_RECEIPT_READ.scope((), serve(owner, leader, &reset)),
        )
        .await?;
    assert!(
        results(&frames)?.is_empty(),
        "inline receipt remains unresolved"
    );
    assert!(!owner.states.command_ingress.resumable(leader));
    let committed: i64 = sqlx::query_scalar("SELECT hunt_interval FROM game_parties")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(committed, 2, "loot must arrive after the reset commits");
    // The lost acknowledgement retired the connection; the next commands need a new one.
    owner.root.await_ready().await?;

    let quantity = 37;
    let character = publish_member_loot(owner, member, index, quantity).await?;

    if let Some(peer) = peer {
        let interval = wire::COMMAND_TYPE_ANALYSER_PARTY_INTERVAL;
        let handle = party_member_handle(member, character).ok_or("member handle")?;
        if matches!(case, HuntCase::ResetLeaderExpiry) {
            expire_leader(h, owner, *leader).await?;
            // Grace release transfers leadership to the next connected member.
            let (kind, body) =
                wire::HuntRequest::Valuation(wire::ValuationSource::Leader, vec![]).encode()?;
            let (status, payload) = peer.send_result(peer.next, kind, &body).await?;
            assert_eq!(status, CommandStatus::Accepted);
            let valued = wire::HuntInterval::decode(&payload)?;
            assert_eq!(
                (valued.number, valued.source),
                (2, wire::ValuationSource::Leader)
            );
            let row = valued
                .members
                .iter()
                .find(|row| row.handle == handle)
                .ok_or("valued totals")?;
            assert_eq!(
                row.loot_value,
                u64::from(quantity),
                "committed interval valuation loot"
            );
            assert!(row.available && !row.incomplete);
        }
        let (status, payload) = peer.send_result(peer.next, interval, &[]).await?;
        assert_eq!(status, CommandStatus::Accepted);
        let current = wire::HuntInterval::decode(&payload)?;
        assert_eq!(current.number, 2);
        let row = current
            .members
            .iter()
            .find(|row| row.handle == handle)
            .ok_or("member totals")?;
        assert_eq!(
            row.loot_value,
            u64::from(quantity),
            "committed interval member loot"
        );
        assert!(row.available && !row.incomplete);
        return Ok(());
    }

    owner
        .recover_pending_use_receipt(leader)
        .await
        .ok_or("party recovery")?;
    owner
        .states
        .command_ingress
        .recover_trade_continuity(leader)
        .ok_or("recovered continuity")?;
    let (_, frames) = serve_from(
        owner,
        leader,
        command,
        &[reset[0], (wire::COMMAND_TYPE_ANALYSER_PARTY_INTERVAL, &[])],
    )
    .await?;
    let replies = results(&frames)?;
    assert_eq!(replies.len(), 2);
    assert_eq!(
        (replies[0].0, replies[0].1),
        (command, CommandStatus::DuplicateReplay)
    );
    assert_eq!(
        (replies[1].0, replies[1].1),
        (command + 1, CommandStatus::Accepted)
    );
    let current = wire::HuntInterval::decode(&replies[1].2)?;
    assert_eq!(current.number, 2);
    let handle = party_member_handle(*leader, character).ok_or("member handle")?;
    let row = current
        .members
        .iter()
        .find(|row| row.handle == handle)
        .ok_or("member totals")?;
    assert_eq!(
        row.loot_value,
        u64::from(quantity),
        "the new interval must include the connected member's gap loot exactly once",
    );
    assert!(row.available && !row.incomplete);
    assert_eq!(
        current
            .members
            .iter()
            .map(|row| row.loot_value)
            .sum::<u64>(),
        u64::from(quantity),
        "only the connected member earned loot in the new interval",
    );
    Ok(())
}

async fn publish_member_loot(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    member: AdmittedSession,
    index: &crate::content::item_ref::ItemDefinitionIndex,
    quantity: u32,
) -> TestResult<[u8; 16]> {
    use crate::combat::{CapturedRewardPrincipal, LootDefinitionRef};
    use crate::durability::item_mint::CommittedItemMint;
    let actor = member.runtime_actor.ok_or("member actor")?;
    let session = member.game_session_id;
    let runtime = owner.runtime.lock().await;
    let lease = runtime
        .bound_attacker_lease(actor, session)
        .map_err(super::debug)?;
    owner.states.analyser.publish_kill_loot(
        &runtime,
        &Default::default(),
        index,
        (
            &CapturedRewardPrincipal {
                actor,
                session,
                character: lease.character_id(),
                lease_generation: lease.generation(),
            },
            "fixture creature",
        ),
        None,
        &[(
            CommittedItemMint {
                transaction_id: [1; 16],
                event_id: [2; 16],
                item_instance_id: [3; 16],
                occurred_at_unix_ms: 0,
                envelope_sha256: [0; 32],
            },
            LootDefinitionRef::new("Item", "oteryn:item.tibia.i3031", "definition-r1"),
            quantity,
        )],
    );
    Ok(*lease.character_id().as_bytes())
}

async fn expire_leader(
    h: &crate::bestiary_postgres_harness::Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut leader: AdmittedSession,
) -> TestResult {
    use crate::durability::character_authority::CharacterAuthorityError;
    use crate::foundation::ControlLossMark;
    use crate::gameplay_transport::connection::{ControllerBinding, GraceExpiryResult};

    let session = leader.game_session_id;
    let actor = leader.runtime_actor.ok_or("leader actor")?;
    let fence = leader.item_fence.ok_or("leader fence")?;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session(session)
            .await?;
    leader.controller = Some(ControllerBinding {
        transport: current.current_transport().ok_or("leader transport")?,
        account_id: crate::bestiary_postgres_harness::id(63),
    });
    // The member stays connected, so its polls share the sole holder with this read.
    let settle = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    let root = loop {
        match h
            .root
            .read_current_character(owner.character, fence.character_id)
            .await
        {
            Err(CharacterAuthorityError::Unavailable(error))
                if error.is_holder_unavailable() && tokio::time::Instant::now() < settle =>
            {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            read => break read.map_err(super::debug)?,
        }
    };
    assert!(owner.track_restored(
        session,
        actor,
        &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
        crate::durability::character_progression::CurrentCharacterGameplayFence {
            character_id: fence.character_id,
            game_session_id: session,
            connection_generation: fence.connection_generation,
            character_lease_generation: fence.character_lease_generation,
            runtime_scope: fence.runtime_scope,
            scope_ownership_generation: fence.scope_ownership_generation,
            expected_character_revision: root.revision,
        },
    ));
    // Seed the same durable and native loss facts as the grace-expiry fixture, with time elapsed.
    let deadline: i64 = sqlx::query_scalar(
        "UPDATE game_durability_reconnect_sessions SET session_state=1, current_transport_ref=NULL,
         control_loss_epoch=1, predecessor_generation=current_generation,
         original_grace_deadline=floor(extract(epoch FROM clock_timestamp()))::bigint-1
         WHERE game_session_id=encode($1,'hex')::uuid RETURNING original_grace_deadline",
    )
    .bind(session.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    owner
        .runtime
        .lock()
        .await
        .record_control_loss(
            actor,
            session,
            ControlLossMark {
                epoch: 1,
                grace_deadline: deadline,
            },
        )
        .map_err(super::debug)?;
    assert_eq!(
        owner.release_after_grace(leader).await,
        GraceExpiryResult::Released
    );
    assert!(
        owner
            .states
            .command_ingress
            .pending_use_receipt(session, leader.item_fence)
            .is_some_and(|pending| pending.is_none())
    );
    Ok(())
}
