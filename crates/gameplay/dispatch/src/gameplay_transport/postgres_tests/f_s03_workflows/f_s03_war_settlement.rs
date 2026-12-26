use super::super::fixture::{Harness, debug, fence, id, run};
use super::super::guild_bank_fixtures::{bank_seed, transport::exchange};
use super::super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::domain::{CharacterId, guild::GuildId};
use crate::durability::{fresh_admission::FreshAdmissionStore, guild_chat_fixture as seed};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority},
    item_fence_of,
};
use oteryn_protocol_oteryn::{CommandStatus, guild_bank as bank, guild_war as war};

#[test]
fn timeout_tie_refunds_each_stake_once_after_lost_settlement_ack_and_rejects_stale_accept()
-> TestResult {
    threaded(
        "timeout_tie_refunds_each_stake_once_after_lost_settlement_ack_and_rejects_stale_accept",
        true,
    )
}

#[test]
fn only_warring_damage_scores_the_limit_frag_and_transfers_the_losing_stake_once() -> TestResult {
    threaded(
        "only_warring_damage_scores_the_limit_frag_and_transfers_the_losing_stake_once",
        false,
    )
}

fn threaded(name: &str, timeout_tie: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(timeout_tie).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "guild war settlement scenario panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(timeout_tie: bool) -> TestResult {
    run(async move |admin| {
        reset();
        let tag = if timeout_tie {
            "s03_war_tie"
        } else {
            "s03_limit_frag"
        };
        let h = Harness::create_with_admission_seed(admin, tag, true, false).await?;
        prepare_current_session(&h).await?;
        let opponent = CharacterId::from_bytes(seed::sid(90, 1)).map_err(debug)?;
        let opposing_account = seed::sid(90, 2);
        seed::historical_character(
            &h.pool,
            90,
            opponent,
            opposing_account,
            id(42),
            "War Opponent",
        )
        .await?;
        let declaring = seed::sid(80, 3);
        let opposing = seed::sid(90, 3);
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        seed::initial_guild_on_connection(
            &mut tx,
            GuildId::from_bytes(declaring).map_err(debug)?,
            id(42),
            "Declaring Guild",
            CharacterId::from_bytes(id(41)).map_err(debug)?,
            id(40),
        )
        .await?;
        seed::initial_guild_on_connection(
            &mut tx,
            GuildId::from_bytes(opposing).map_err(debug)?,
            id(42),
            "Opposing Guild",
            opponent,
            opposing_account,
        )
        .await?;
        tx.commit().await?;
        let guest = seed::historical_session(&h.pool, 90, fence(1)?.item_fence()).await?;
        bank_seed::balance(&h, id(40), id(41), 40_000, 160).await?;
        bank_seed::balance(&h, opposing_account, *opponent.as_bytes(), 30_000, 180).await?;

        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(deps.admitted.game_session_id)
            .await?;
        let mut leader = deps.admitted;
        leader.first_entry = FirstEntryOutcome::Positioned;
        leader.item_fence = item_fence_of(current);
        let caps = [
            bank::CAPABILITY_GUILD_BANK_V1,
            war::CAPABILITY_GUILD_WAR_V1,
            war::CAPABILITY_GUILD_WAR_ESCROW_V1,
            bank::CAPABILITY_GUILD_BANK_ENTRY_SOURCE_V1,
            war::CAPABILITY_GUILD_WAR_STAKES_V1,
        ];
        leader.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &caps)
                .ok_or("war capabilities")?;
        assert_eq!(leader.continuity.selected_capabilities.as_slice(), caps);
        let actor = {
            let mut runtime = owner.runtime.lock().await;
            let reservation = runtime
                .reserve_fresh_session(guest.game_session_id)
                .map_err(debug)?;
            let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            actor
        };
        deps.initialize_player(&owner, actor, guest.game_session_id)
            .await;
        let mut rival = AdmittedSession {
            game_session_id: guest.game_session_id,
            runtime_actor: Some(actor),
            item_fence: Some(guest),
            controller: None,
            ..leader
        };
        for (session, guild, amount) in [
            (&mut leader, declaring, 20_000),
            (&mut rival, opposing, 15_000),
        ] {
            let command = bank::encode_guild_bank_intent(&bank::GuildBankIntent {
                guild,
                action: bank::GuildBankAction::Deposit(amount),
            })
            .map_err(debug)?;
            let id = session.continuity.next_command_id;
            let (status, reply) = exchange(
                &owner,
                session,
                id,
                bank::COMMAND_TYPE_GUILD_BANK_INTENT,
                &command,
            )
            .await?;
            assert_eq!(status, CommandStatus::Accepted);
            let reply = bank::decode_guild_bank_reply(&reply).map_err(debug)?;
            assert_eq!((reply.code, reply.guild_balance), (1, amount));
        }

        if timeout_tie {
            fill_ledger(&owner, &mut leader, declaring).await?;
        }

        // Tibia manual 5.8.4 sets the 1,000 gp fee and returns each stake on an exact tie.
        // https://www.tibia.com/gameguides/?section=guilds&subtopic=manual
        let stakes = war::GuildWarStakes {
            declaring: 3_000,
            opposing: 5_000,
        };
        let declaration = war::encode_guild_war_intent(&war::GuildWarIntent::DeclareWithStakes {
            opponent: opposing,
            frag_limit: 10,
            duration_days: 7,
            stakes,
        })
        .map_err(debug)?;
        let id = leader.continuity.next_command_id;
        let (status, declared) = exchange(
            &owner,
            &mut leader,
            id,
            war::COMMAND_TYPE_GUILD_WAR_INTENT,
            &declaration,
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        let result = war::decode_guild_war_result(&declared).map_err(debug)?;
        assert_eq!((result.code, result.stakes), (1, Some(stakes)));
        assert_eq!(balances(&h, declaring, opposing).await?, (16_000, 15_000));
        let accept = war::encode_guild_war_intent(&war::GuildWarIntent::Accept { war: result.war })
            .map_err(debug)?;
        let id = rival.continuity.next_command_id;
        assert_eq!(
            exchange(
                &owner,
                &mut rival,
                id,
                war::COMMAND_TYPE_GUILD_WAR_INTENT,
                &accept
            )
            .await?,
            (CommandStatus::Accepted, declared.clone()),
        );
        assert_eq!(balances(&h, declaring, opposing).await?, (16_000, 9_000));

        let world = leader.world_id;
        let accepted_epoch: String = sqlx::query_scalar(
            "SELECT accepted_reset_epoch::text FROM game_guild_wars WHERE war_id=encode($1,'hex')::uuid",
        ).bind(result.war.as_slice()).fetch_one(&h.pool).await?;
        let epoch = accepted_epoch.parse::<i32>()? + 1;
        let mut reset = h.pool.begin().await?;
        sqlx::query("INSERT INTO game_world_reset_epochs
            (world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
            VALUES(encode($1,'hex')::uuid,$2,$3,'guild-war-fixture',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,clock_timestamp(),to_char(game_server_save_day(clock_timestamp()),'YYYY-MM'))")
            .bind(world.as_bytes().as_slice()).bind(epoch).bind([7_u8;32].as_slice()).execute(&mut *reset).await?;
        sqlx::query(
            "INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,$2)
            ON CONFLICT(world_id) DO UPDATE SET reset_epoch=excluded.reset_epoch",
        )
        .bind(world.as_bytes().as_slice())
        .bind(epoch)
        .execute(&mut *reset)
        .await?;
        reset.commit().await?;
        assert_eq!(
            h.root
                .finish_due_guild_wars(&authority, &h.node, world)
                .await?,
            0
        );
        if !timeout_tie {
            score_limit_frag(&h, &owner, leader, result.war).await?;
            assert_eq!(
                h.root
                    .finish_due_guild_wars(&authority, &h.node, world)
                    .await?,
                1
            );
            let terminal: (i16, i16, i32, i32) = sqlx::query_as(
                "SELECT state,ended_reason,declaring_frags,opposing_frags FROM game_guild_wars
                 WHERE war_id=encode($1,'hex')::uuid",
            )
            .bind(result.war.as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(terminal, (3, 1, 0, 10));
            assert_eq!(balances(&h, declaring, opposing).await?, (16_000, 17_000));
            let settled = bank_seed::financial_snapshot(&h).await?;
            assert_eq!(
                h.root
                    .finish_due_guild_wars(&authority, &h.node, world)
                    .await?,
                0
            );
            assert_eq!(bank_seed::financial_snapshot(&h).await?, settled);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }

        // Model an already elapsed deadline and a nonzero tied score.
        let changed = sqlx::query(
            "UPDATE game_guild_wars SET declaring_frags=4,opposing_frags=4,
            started_at=floor(extract(epoch FROM clock_timestamp())*1000)::bigint-8*86400000::bigint,
            ends_at=floor(extract(epoch FROM clock_timestamp())*1000)::bigint-86400000
            WHERE war_id=encode($1,'hex')::uuid AND state=2",
        )
        .bind(result.war.as_slice())
        .execute(&h.pool)
        .await?
        .rows_affected();
        assert_eq!(changed, 1);

        // The first commit ends the look for due wars; the second is the settlement.
        let (lost, committed) = crate::durability::with_single_stalled_commit_response(
            1,
            h.root.finish_due_guild_wars(&authority, &h.node, world),
        )
        .await;
        assert!(committed, "settlement must reach PostgreSQL COMMIT");
        assert!(
            lost.is_err(),
            "the worker lost the settlement acknowledgement"
        );
        let terminal: (i16, i16, i32, i32) = sqlx::query_as(
            "SELECT state,ended_reason,declaring_frags,opposing_frags FROM game_guild_wars
             WHERE war_id=encode($1,'hex')::uuid",
        )
        .bind(result.war.as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(terminal, (3, 2, 4, 4));
        assert_eq!(balances(&h, declaring, opposing).await?, (19_000, 14_000));
        super::super::maintain_ready(&h.root).await?;
        let first = page(&owner, &mut leader, declaring, None).await?;
        let current = bank::decode_guild_bank_reply(&first).map_err(debug)?;
        assert_eq!(
            (current.code, current.bank_balance, current.guild_balance),
            (1, 20_000, 19_000)
        );
        let cursor = current.next.ok_or("first history cursor")?;
        let older = page(&owner, &mut leader, declaring, Some(cursor)).await?;
        let previous = bank::decode_guild_bank_reply(&older).map_err(debug)?;
        assert_eq!(
            (
                previous.code,
                previous.bank_balance,
                previous.guild_balance,
                previous.next
            ),
            (1, 20_000, 19_000, None)
        );
        assert_eq!(current.entries.len(), bank::MAX_LEDGER_ENTRIES);
        assert_eq!(
            current.entries.last().ok_or("recent entry")?.ordinal,
            cursor
        );
        assert_eq!(previous.entries.len(), 3);
        assert!(previous.entries.iter().all(|entry| entry.ordinal < cursor));
        for (label, bytes) in [
            ("DECLARATION", &declared),
            ("FIRST_PAGE", &first),
            ("OLDER_PAGE", &older),
        ] {
            let hex = bytes
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            eprintln!("S03_CLIENT_RECORDING {label}={hex}");
        }
        let settled = bank_seed::financial_snapshot(&h).await?;
        super::super::maintain_ready(&h.root).await?;
        let id = rival.continuity.next_command_id;
        assert_eq!(
            exchange(
                &owner,
                &mut rival,
                id,
                war::COMMAND_TYPE_GUILD_WAR_INTENT,
                &accept
            )
            .await?,
            (CommandStatus::Rejected, Vec::new()),
        );
        assert_eq!(bank_seed::financial_snapshot(&h).await?, settled);
        let after: (i16, i16, i32, i32) = sqlx::query_as(
            "SELECT state,ended_reason,declaring_frags,opposing_frags FROM game_guild_wars
             WHERE war_id=encode($1,'hex')::uuid",
        )
        .bind(result.war.as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(after, terminal);

        let successor = handoff(&h, leader).await?;
        assert!(
            h.root
                .finish_due_guild_wars(&authority, &h.node, world)
                .await
                .is_err()
        );
        let restarted = h.independent_root()?;
        assert!(restarted.maintain_ready_once().await?);
        let restarted_authority = restarted
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        assert_eq!(
            restarted
                .finish_due_guild_wars(&restarted_authority, &successor, world)
                .await?,
            0
        );
        assert_eq!(bank_seed::financial_snapshot(&h).await?, settled);
        drop(restarted_authority);
        drop(restarted);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn balances(h: &Harness, declaring: [u8; 16], opposing: [u8; 16]) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT balance FROM game_guild_bank_balances WHERE guild_id=encode($1,'hex')::uuid),
                (SELECT balance FROM game_guild_bank_balances WHERE guild_id=encode($2,'hex')::uuid)",
    ).bind(declaring.as_slice()).bind(opposing.as_slice()).fetch_one(&h.pool).await?)
}

async fn handoff(
    h: &Harness,
    from: AdmittedSession,
) -> TestResult<crate::durability::runtime_scope_assignment::NodeIncarnationProof> {
    use crate::durability::runtime_scope_assignment::{
        AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
        RuntimeScopeAssignmentWriter,
    };
    let scope = from
        .item_fence
        .ok_or("declaring leader fence")?
        .runtime_scope;
    sqlx::query(
        "INSERT INTO game_control_scope_grants VALUES
        (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 2)",
    )
    .bind(from.world_id.as_bytes().as_slice())
    .bind(from.channel_id.as_bytes().as_slice())
    .execute(&h.pool)
    .await?;
    let predecessor = h
        .root
        .read_runtime_scope_predecessor(scope)
        .await
        .map_err(debug)?
        .ok_or("source assignment")?;
    let successor = super::super::fixture::registered_node(&h.root, 2).await?;
    let writer = RuntimeScopeAssignmentWriter::open(h.root.clone(), "sequencer-writer")
        .await
        .map_err(debug)?;
    let AssignmentOutcome::Committed(replacement) = writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes([201; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            command: AssignmentCommand::Replace {
                scope,
                predecessor,
                target: successor.fact(),
            },
        })
        .await
        .map_err(debug)?
    else {
        return Err("guild war node handoff was refused".into());
    };
    assert_eq!(replacement.assignment.ownership_generation, 2);
    Ok(successor)
}

async fn score_limit_frag(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    victim: AdmittedSession,
    war: [u8; 16],
) -> TestResult {
    use crate::durability::pvp_death_consequences::{PvpContributorKind, PvpDeathContributor};
    // Tibia manual 5.8.4: only opposing guild members score toward the agreed kill target.
    // https://www.tibia.com/gameguides/?section=guilds&subtopic=manual
    // Seed the prior score, then settle the actual tenth death (including a replay).
    sqlx::query("UPDATE game_guild_wars SET opposing_frags=9 WHERE war_id=encode($1,'hex')::uuid")
        .bind(war.as_slice())
        .execute(&h.pool)
        .await?;
    super::super::fixture::pvp_source_death_fixture::seed_root(&h.pool, 41, 60, 42).await?;
    sqlx::query(
        "INSERT INTO game_character_pvp_state(character_id,world_id)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid) ON CONFLICT DO NOTHING",
    )
    .bind(id(41).as_slice())
    .bind(id(42).as_slice())
    .execute(&h.pool)
    .await?;
    let opponent = seed::sid(90, 1);
    let outsider = id(60);
    for (ordinal, attacker) in [(0_i16, opponent), (1_i16, outsider)] {
        sqlx::query("INSERT INTO game_character_pvp_ledger(victim_character_id,contributor_character_id,buckets,last_at,compact,compact_kind)
            VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'[]',clock_timestamp(),true,1)")
            .bind(id(41).as_slice()).bind(attacker.as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_character_pvp_harm(game_session_id,command_id,ordinal,victim,attacker,binding,damage,unjustified,created_at)
            VALUES(encode($1,'hex')::uuid,211,$2,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5,100,false,clock_timestamp()+$2*interval '1 second')")
            .bind(victim.game_session_id.as_bytes().as_slice()).bind(ordinal).bind(id(41).as_slice()).bind(attacker.as_slice()).bind([211_u8;32].as_slice()).execute(&h.pool).await?;
    }
    let mut request = crate::gameplay_transport::death_ml_loss_postgres::death(211)?;
    request.pvp_contributors = [outsider, opponent]
        .into_iter()
        .map(|character| {
            Ok(PvpDeathContributor {
                character_id: CharacterId::from_bytes(character).map_err(debug)?,
                kind: PvpContributorKind::Damage,
                unjustified: false,
            })
        })
        .collect::<TestResult<Vec<_>>>()?;
    let mut current = fence(1)?;
    current.character_lease_generation = 2;
    owner
        .settle_source_player_death(current, request.clone(), None, None)
        .await
        .map_err(debug)?;
    owner
        .settle_source_player_death(current, request, None, None)
        .await
        .map_err(debug)?;
    let killers: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(killer_character_id) FROM game_guild_war_frags WHERE war_id=encode($1,'hex')::uuid",
    ).bind(war.as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(killers, [opponent.to_vec()]);
    Ok(())
}

async fn fill_ledger(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    session: &mut AdmittedSession,
    guild: [u8; 16],
) -> TestResult {
    let withdraw = bank::encode_guild_bank_intent(&bank::GuildBankIntent {
        guild,
        action: bank::GuildBankAction::Withdraw(1),
    })
    .map_err(debug)?;
    let deposit = bank::encode_guild_bank_intent(&bank::GuildBankIntent {
        guild,
        action: bank::GuildBankAction::Deposit(1),
    })
    .map_err(debug)?;
    tokio::time::timeout(
        std::time::Duration::from_secs(30),
        super::super::admitted_wire_fixtures::drive(owner, session, async |peer| {
            for _ in 0..bank::MAX_LEDGER_ENTRIES / 2 {
                for (intent, expected) in [(&withdraw, 19_999), (&deposit, 20_000)] {
                    let reply = peer
                        .send(peer.next, bank::COMMAND_TYPE_GUILD_BANK_INTENT, intent)
                        .await?;
                    let result = bank::decode_guild_bank_reply(&reply).map_err(debug)?;
                    assert_eq!((result.code, result.guild_balance), (1, expected));
                }
            }
            Ok(())
        }),
    )
    .await?
}

async fn page(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    session: &mut AdmittedSession,
    guild: [u8; 16],
    before: Option<u64>,
) -> TestResult<Vec<u8>> {
    let payload = bank::encode_guild_bank_query(&bank::GuildBankQuery {
        guild: Some(guild),
        before,
        after_claim: None,
    })
    .map_err(debug)?;
    let id = session.continuity.next_command_id;
    let (status, reply) = exchange(
        owner,
        session,
        id,
        bank::COMMAND_TYPE_GUILD_BANK_QUERY,
        &payload,
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    Ok(reply)
}
