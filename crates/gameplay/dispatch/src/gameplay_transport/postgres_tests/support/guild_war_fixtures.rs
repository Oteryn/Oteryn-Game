//! Shared fixture for full-dispatch war cases across PG shards.
use super::fixture::{Harness, debug, fence, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::domain::{CharacterId, guild::GuildId};
use crate::durability::guild_chat_fixture as seed;
use crate::durability::pvp_death_consequences::{PvpContributorKind, PvpDeathContributor};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority,
};
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::guild_war::*;

use super::{guild_bank_fixtures, guild_wire_fixtures};
use crate::foundation::WorldId;
use oteryn_protocol_oteryn::{guild_bank as bank, guild_war as war};

pub(super) fn threaded_scenario(warring_killer: bool, exercise_escrow: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            scenario(warring_killer, exercise_escrow).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "guild war dispatch panicked")??;
    Ok(())
}

async fn command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: &mut AdmittedSession,
    intent: GuildWarIntent,
) -> TestResult<GuildWarResult> {
    let command_id = session.continuity.next_command_id;
    let (status, bytes) = super::guild_wire_fixtures::exchange(
        owner,
        session,
        command_id,
        COMMAND_TYPE_GUILD_WAR_INTENT,
        &encode_guild_war_intent(&intent).map_err(debug)?,
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    let result = decode_guild_war_result(&bytes).map_err(debug)?;
    assert_eq!(result.code, 1);
    Ok(result)
}

async fn score(h: &Harness, war: [u8; 16]) -> TestResult<(i16, i32, i32, Option<i16>)> {
    Ok(sqlx::query_as("SELECT state,declaring_frags,opposing_frags,ended_reason FROM game_guild_wars WHERE war_id=encode($1,'hex')::uuid")
        .bind(war.as_slice()).fetch_one(&h.pool).await?)
}

fn scenario(warring_killer: bool, exercise_escrow: bool) -> TestResult {
    run(|admin| async move {
        reset();
        let tag = match (warring_killer, exercise_escrow) {
            (_, true) => "guild_war_escrow",
            (true, false) => "guild_war_frag_limit",
            (false, false) => "guild_war_timeout",
        };
        let h = Harness::create_with_admission_seed(admin, tag, true, false).await?;
        prepare_current_session(&h).await?;
        let opponent_character = CharacterId::from_bytes(seed::sid(90, 1)).map_err(debug)?;
        seed::historical_character(
            &h.pool,
            90,
            opponent_character,
            seed::sid(90, 2),
            id(42),
            "War Opponent",
        )
        .await?;
        let declaring = GuildId::from_bytes(seed::sid(80, 3)).map_err(debug)?;
        let opposing = GuildId::from_bytes(seed::sid(90, 3)).map_err(debug)?;
        let mut roster = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *roster)
            .await?;
        seed::initial_guild_on_connection(
            &mut roster,
            declaring,
            id(42),
            "Declaring Guild",
            CharacterId::from_bytes(id(41)).map_err(debug)?,
            id(40),
        )
        .await?;
        seed::initial_guild_on_connection(
            &mut roster,
            opposing,
            id(42),
            "Opposing Guild",
            opponent_character,
            seed::sid(90, 2),
        )
        .await?;
        roster.commit().await?;
        let mut guest_base = fence(1)?.item_fence();
        guest_base.character_lease_generation = 1;
        let guest = seed::historical_session(&h.pool, 90, guest_base).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(|error| format!("open authority: {error:?}"))?;
        super::fixture::pvp_source_death_fixture::seed_root(&h.pool, 41, 60, 42).await?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let (current, _) =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?;
        let mut leader = deps.admitted;
        leader.first_entry = FirstEntryOutcome::Positioned;
        leader.item_fence = item_fence_of(current);
        leader.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[
                oteryn_protocol_oteryn::guild_bank::CAPABILITY_GUILD_BANK_V1,
                CAPABILITY_GUILD_WAR_V1,
            ],
        )
        .ok_or("guild war capability was not offered")?;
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
        let mut opponent = AdmittedSession {
            game_session_id: guest.game_session_id,
            runtime_actor: Some(actor),
            item_fence: Some(guest),
            controller: None,
            ..leader
        };
        // A legacy connection cannot submit this command even though it is registered.
        let selected = leader.continuity.selected_capabilities;
        leader.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[])
                .ok_or("empty selection")?;
        let denied_id = leader.continuity.next_command_id;
        let (status, _) = super::guild_wire_fixtures::exchange(
            &owner,
            &mut leader,
            denied_id,
            COMMAND_TYPE_GUILD_WAR_INTENT,
            &encode_guild_war_intent(&GuildWarIntent::Declare {
                opponent: *opposing.as_bytes(),
                frag_limit: 10,
                duration_days: 7,
            })
            .map_err(debug)?,
        )
        .await?;
        assert_eq!(status, CommandStatus::Rejected);
        leader.continuity.selected_capabilities = selected;
        let world = leader.world_id;
        save(&h, world, 0).await?;
        fund(
            &h,
            &owner,
            &mut leader,
            *declaring.as_bytes(),
            id(40),
            id(41),
            160,
        )
        .await?;
        if exercise_escrow {
            refund_and_timeout_cases(
                &h,
                &owner,
                &mut leader,
                &mut opponent,
                *declaring.as_bytes(),
                *opposing.as_bytes(),
            )
            .await?;
        } else {
            fund(
                &h,
                &owner,
                &mut opponent,
                *opposing.as_bytes(),
                seed::sid(90, 2),
                seed::sid(90, 1),
                180,
            )
            .await?;
        }
        let opening = balances(&h, *declaring.as_bytes(), *opposing.as_bytes()).await?;
        let fee = fee(&h).await?;
        let stake = if warring_killer || exercise_escrow {
            2 * fee
        } else {
            0
        };
        let receipts_before: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_guild_war_commands")
                .fetch_one(&h.pool)
                .await?;
        // Global: same-World declaration, agreed 10..1000 kills and 7..180 days.
        // https://www.tibia.com/gameguides/?section=guilds&subtopic=manual (5.8.4)
        let opponent_guild = *opposing.as_bytes();
        let declaration = if stake == 0 {
            GuildWarIntent::Declare {
                opponent: opponent_guild,
                frag_limit: 10,
                duration_days: 7,
            }
        } else {
            GuildWarIntent::DeclareStaked {
                opponent: opponent_guild,
                frag_limit: 10,
                duration_days: 7,
                stake_gold: u32::try_from(stake)?,
            }
        };
        let declared = command(&owner, &mut leader, declaration).await?;
        assert_eq!(declared.score, Some([0, 0]));
        assert_eq!(declared.outcome, None);
        assert_eq!(score(&h, declared.war).await?, (1, 0, 0, None));
        assert_eq!(
            balances(&h, *declaring.as_bytes(), *opposing.as_bytes()).await?,
            [opening[0] - stake - fee, opening[1]]
        );
        let timing: (Option<i64>, Option<i64>) = sqlx::query_as(
            "SELECT started_at,ends_at FROM game_guild_wars WHERE war_id=encode($1,'hex')::uuid",
        )
        .bind(declared.war.as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(timing, (None, None));
        let accept = GuildWarIntent::Accept { war: declared.war };
        let accepted_id = opponent.continuity.next_command_id;
        assert_eq!(command(&owner, &mut opponent, accept).await?, declared);
        assert_eq!(score(&h, declared.war).await?, (1, 0, 0, None));
        assert_eq!(
            balances(&h, *declaring.as_bytes(), *opposing.as_bytes()).await?,
            [opening[0] - stake - fee, opening[1] - stake - fee]
        );
        assert_eq!(
            h.root
                .finish_due_guild_wars(&authority, &h.node, world)
                .await?,
            0
        );
        assert_eq!(score(&h, declared.war).await?, (1, 0, 0, None));
        save(&h, world, if exercise_escrow { 2 } else { 1 }).await?;
        assert_eq!(
            h.root
                .finish_due_guild_wars(&authority, &h.node, world)
                .await?,
            0
        );
        assert_eq!(score(&h, declared.war).await?, (2, 0, 0, None));
        let duration: i64 = sqlx::query_scalar(
            "SELECT ends_at-started_at FROM game_guild_wars WHERE war_id=encode($1,'hex')::uuid",
        )
        .bind(declared.war.as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(duration, 7 * 86_400_000);
        let (status, bytes) = super::guild_wire_fixtures::exchange(
            &owner,
            &mut opponent,
            accepted_id,
            COMMAND_TYPE_GUILD_WAR_INTENT,
            &encode_guild_war_intent(&accept).map_err(debug)?,
        )
        .await?;
        assert_eq!(status, CommandStatus::DuplicateReplay);
        assert_eq!(decode_guild_war_result(&bytes).map_err(debug)?, declared);
        let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_guild_war_commands")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(receipts, receipts_before + 2);
        // Neither side has won and the deadline is still in the future.
        assert_eq!(
            h.root
                .finish_due_guild_wars(&authority, &h.node, leader.world_id)
                .await
                .map_err(|error| format!("finish guild wars: {error:?}"))?,
            0
        );

        // The native receipt also survives loss of the Channel's retained command reply.
        let crate::gameplay_transport::guild_intent::GuildReply::Payload(native) = owner
            .guild_command(
                opponent,
                accepted_id,
                COMMAND_TYPE_GUILD_WAR_INTENT,
                &encode_guild_war_intent(&accept).map_err(debug)?,
            )
            .await
        else {
            return Err("native war replay failed".into());
        };
        assert_eq!(native, bytes);

        assert!(matches!(
            owner
                .guild_command(
                    opponent,
                    accepted_id,
                    COMMAND_TYPE_GUILD_WAR_INTENT,
                    &encode_guild_war_intent(&GuildWarIntent::Declare {
                        opponent: *declaring.as_bytes(),
                        frag_limit: 20,
                        duration_days: 7,
                    })
                    .map_err(debug)?,
                )
                .await,
            crate::gameplay_transport::guild_intent::GuildReply::Rejected
        ));

        // Exercise the production death seam with ledger evidence, as the sibling PvP suite does.
        // The native death receipt prevents double scoring.
        // Global does not specify last-hit versus most-damage attribution. Follow pinned Canary
        // 47dfd51f45280a59a1d3e50ba7edd573d7234446, data/scripts/creaturescripts/player/death.lua,
        // handleGuildWar: the killing player and victim must belong to opposing warring guilds.
        let (tag, killer, expected) = if warring_killer {
            // Prior kills are fixture data; this real death reaches the agreed frag limit.
            sqlx::query(
                "UPDATE game_guild_wars SET opposing_frags=9 WHERE war_id=encode($1,'hex')::uuid",
            )
            .bind(declared.war.as_slice())
            .execute(&h.pool)
            .await?;
            (211, seed::sid(90, 1), 10)
        } else {
            (210, id(60), 0)
        };
        {
            sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid) ON CONFLICT DO NOTHING")
                .bind(id(41).as_slice()).bind(id(42).as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_character_pvp_ledger(victim_character_id,contributor_character_id,buckets,last_at,compact,compact_kind) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'[]',clock_timestamp(),true,1)")
                .bind(id(41).as_slice()).bind(killer.as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_character_pvp_harm(game_session_id,command_id,ordinal,victim,attacker,binding,damage,unjustified) VALUES(encode($1,'hex')::uuid,$2,0,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5,100,false)")
                .bind(id(50).as_slice()).bind(i64::from(tag)).bind(id(41).as_slice()).bind(killer.as_slice()).bind([tag;32].as_slice()).execute(&h.pool).await?;
            let mut request = crate::gameplay_transport::death_ml_loss_postgres::death(tag)?;
            request.pvp_contributors = vec![PvpDeathContributor {
                character_id: CharacterId::from_bytes(killer).map_err(debug)?,
                kind: PvpContributorKind::Damage,
                unjustified: false,
            }];
            let mut current = fence(1)?;
            current.character_lease_generation = 2;
            owner
                .settle_source_player_death(current, request.clone(), None, None)
                .await
                .map_err(|error| format!("settle guild war death: {error:?}"))?;
            owner
                .settle_source_player_death(current, request, None, None)
                .await
                .map_err(|error| format!("replay guild war death: {error:?}"))?;
            assert_eq!(score(&h, declared.war).await?, (2, 0, expected, None));
            let frags: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_guild_war_frags WHERE war_id=encode($1,'hex')::uuid",
            )
            .bind(declared.war.as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(frags, i64::from(warring_killer));
        }
        if !warring_killer {
            sqlx::query("UPDATE game_guild_wars SET started_at=floor(extract(epoch FROM clock_timestamp())*1000)::bigint-8*86400000::bigint,ends_at=floor(extract(epoch FROM clock_timestamp())*1000)::bigint-86400000 WHERE war_id=encode($1,'hex')::uuid")
                .bind(declared.war.as_slice()).execute(&h.pool).await?;
        }
        assert_eq!(
            h.root
                .finish_due_guild_wars(&authority, &h.node, leader.world_id)
                .await
                .map_err(|error| format!("finish guild wars: {error:?}"))?,
            1
        );
        assert_eq!(
            score(&h, declared.war).await?,
            (3, 0, expected, Some(if warring_killer { 1 } else { 2 }))
        );
        let crate::gameplay_transport::guild_intent::GuildReply::Payload(readback) = owner
            .guild_command(
                opponent,
                accepted_id,
                COMMAND_TYPE_GUILD_WAR_INTENT,
                &encode_guild_war_intent(&accept).map_err(debug)?,
            )
            .await
        else {
            return Err("ended war readback failed".into());
        };
        let readback = decode_guild_war_result(&readback).map_err(debug)?;
        assert_eq!(readback.score, Some([0, u16::try_from(expected)?]));
        assert_eq!(readback.outcome, Some(if warring_killer { 1 } else { 2 }));
        assert_eq!(
            h.root
                .finish_due_guild_wars(&authority, &h.node, leader.world_id)
                .await
                .map_err(|error| format!("finish guild wars: {error:?}"))?,
            0
        );
        let expected_balances = if warring_killer {
            [opening[0] - stake - fee, opening[1] + stake - fee]
        } else {
            [opening[0] - fee, opening[1] - fee]
        };
        assert_eq!(
            balances(&h, *declaring.as_bytes(), *opposing.as_bytes()).await?,
            expected_balances
        );
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn save(h: &Harness, world: WorldId, epoch: i32) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
        VALUES(encode($1,'hex')::uuid,$2,$3,'guild-war-fixture',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,clock_timestamp(),to_char((clock_timestamp() AT TIME ZONE 'Europe/Berlin')-interval '6 hours','YYYY-MM'))
        ON CONFLICT(world_id,reset_epoch) DO NOTHING")
        .bind(world.as_bytes().as_slice()).bind(epoch).bind([7_u8;32].as_slice()).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,$2)
        ON CONFLICT(world_id) DO UPDATE SET reset_epoch=excluded.reset_epoch
        WHERE game_world_reset_active.reset_epoch<excluded.reset_epoch",
    )
    .bind(world.as_bytes().as_slice())
    .bind(epoch)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn fee(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT game_war_fee()")
        .fetch_one(&h.pool)
        .await?)
}

async fn fund(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: &mut AdmittedSession,
    guild: [u8; 16],
    account: [u8; 16],
    actor: [u8; 16],
    fixture_tag: u8,
) -> TestResult {
    let fee = fee(h).await?;
    guild_bank_fixtures::bank_seed::balance(h, account, actor, 30 * fee, fixture_tag).await?;
    let deposit = bank::GuildBankIntent {
        guild,
        action: bank::GuildBankAction::Deposit(u64::try_from(20 * fee)?),
    };
    let command_id = session.continuity.next_command_id;
    let (status, bytes) = guild_bank_fixtures::transport::exchange(
        owner,
        session,
        command_id,
        bank::COMMAND_TYPE_GUILD_BANK_INTENT,
        &bank::encode_guild_bank_intent(&deposit).map_err(debug)?,
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(
        bank::decode_guild_bank_reply(&bytes).map_err(debug)?.code,
        1
    );
    Ok(())
}

async fn balances(h: &Harness, declaring: [u8; 16], opposing: [u8; 16]) -> TestResult<[i64; 2]> {
    let (declaring, opposing) = sqlx::query_as(
        "SELECT coalesce((SELECT balance FROM game_guild_bank_balances WHERE guild_id=encode($1,'hex')::uuid),0),
                coalesce((SELECT balance FROM game_guild_bank_balances WHERE guild_id=encode($2,'hex')::uuid),0)",
    ).bind(declaring.as_slice()).bind(opposing.as_slice()).fetch_one(&h.pool).await?;
    Ok([declaring, opposing])
}

async fn rejected(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: &mut AdmittedSession,
    intent: war::GuildWarIntent,
) -> TestResult {
    let command_id = session.continuity.next_command_id;
    let (status, _) = guild_wire_fixtures::exchange(
        owner,
        session,
        command_id,
        war::COMMAND_TYPE_GUILD_WAR_INTENT,
        &war::encode_guild_war_intent(&intent).map_err(debug)?,
    )
    .await?;
    assert_eq!(status, CommandStatus::Rejected);
    Ok(())
}

async fn refund_and_timeout_cases(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    leader: &mut AdmittedSession,
    opponent: &mut AdmittedSession,
    declaring: [u8; 16],
    opposing: [u8; 16],
) -> TestResult {
    use war::GuildWarIntent::*;
    let fee = fee(h).await?;
    let stake = 2 * fee + 1;
    let opening = balances(h, declaring, opposing).await?;
    let declaration = DeclareStaked {
        opponent: opposing,
        frag_limit: 10,
        duration_days: 7,
        stake_gold: u32::try_from(stake)?,
    };
    let reverse = DeclareStaked {
        opponent: declaring,
        frag_limit: 10,
        duration_days: 7,
        stake_gold: u32::try_from(stake)?,
    };
    // Fail after the war and the reserve have been written but before the durable command receipt.
    // The next attempt uses the same command ID through the full stream.
    sqlx::raw_sql(
        "CREATE FUNCTION guild_war_test_fail() RETURNS trigger LANGUAGE plpgsql
        AS $$ BEGIN RAISE EXCEPTION 'injected war receipt failure'; END $$;
        CREATE TRIGGER guild_war_test_fail BEFORE INSERT ON game_guild_war_commands
        FOR EACH ROW EXECUTE FUNCTION guild_war_test_fail()",
    )
    .execute(&h.pool)
    .await?;
    let command_id = leader.continuity.next_command_id;
    let result = owner
        .guild_command(
            *leader,
            command_id,
            war::COMMAND_TYPE_GUILD_WAR_INTENT,
            &war::encode_guild_war_intent(&declaration).map_err(debug)?,
        )
        .await;
    assert!(matches!(
        result,
        crate::gameplay_transport::guild_intent::GuildReply::Unavailable
    ));
    assert_eq!(balances(h, declaring, opposing).await?, opening);
    let wars: i64 = sqlx::query_scalar("SELECT count(*) FROM game_guild_wars")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(wars, 0);
    sqlx::raw_sql("DROP TRIGGER guild_war_test_fail ON game_guild_war_commands; DROP FUNCTION guild_war_test_fail()")
        .execute(&h.pool).await?;

    rejected(owner, opponent, reverse).await?;
    assert_eq!(balances(h, declaring, opposing).await?, opening);
    let war = command(owner, leader, declaration).await?.war;
    rejected(owner, leader, Accept { war }).await?;
    rejected(owner, opponent, Cancel { war }).await?;
    rejected(owner, opponent, Accept { war }).await?;
    assert_eq!(score(h, war).await?, (1, 0, 0, None));
    assert_eq!(
        balances(h, declaring, opposing).await?,
        [opening[0] - stake - fee, 0]
    );

    let refuse = Refuse { war };
    let command_id = opponent.continuity.next_command_id;
    command(owner, opponent, refuse).await?;
    assert_eq!(score(h, war).await?, (3, 0, 0, Some(3)));
    let (status, reply) = guild_wire_fixtures::exchange(
        owner,
        opponent,
        command_id,
        war::COMMAND_TYPE_GUILD_WAR_INTENT,
        &war::encode_guild_war_intent(&refuse).map_err(debug)?,
    )
    .await?;
    assert_eq!(status, CommandStatus::DuplicateReplay);
    assert_eq!(
        war::decode_guild_war_result(&reply).map_err(debug)?.war,
        war
    );
    assert_eq!(balances(h, declaring, opposing).await?, opening);

    fund(
        h,
        owner,
        opponent,
        opposing,
        seed::sid(90, 2),
        seed::sid(90, 1),
        180,
    )
    .await?;
    let opening = balances(h, declaring, opposing).await?;
    let war = command(owner, leader, declaration).await?.war;
    command(owner, opponent, Accept { war }).await?;
    command(owner, leader, Cancel { war }).await?;
    assert_eq!(score(h, war).await?, (3, 0, 0, Some(4)));
    assert_eq!(balances(h, declaring, opposing).await?, opening);

    let war = command(owner, leader, declaration).await?.war;
    command(owner, opponent, Accept { war }).await?;
    let world = leader.world_id;
    save(h, world, 1).await?;
    rejected(owner, leader, Cancel { war }).await?;
    assert_eq!(
        h.root
            .finish_due_guild_wars(owner.character, &h.node, world)
            .await?,
        0
    );
    rejected(owner, leader, Cancel { war }).await?;
    sqlx::query(
        "UPDATE game_guild_wars SET declaring_frags=3,opposing_frags=2,
        started_at=floor(extract(epoch FROM clock_timestamp())*1000)::bigint-8*86400000::bigint,
        ends_at=floor(extract(epoch FROM clock_timestamp())*1000)::bigint-86400000
        WHERE war_id=encode($1,'hex')::uuid",
    )
    .bind(war.as_slice())
    .execute(&h.pool)
    .await?;
    assert_eq!(
        h.root
            .finish_due_guild_wars(owner.character, &h.node, world)
            .await?,
        1
    );
    assert_eq!(score(h, war).await?, (3, 3, 2, Some(2)));
    let prize = stake * 3 / 10;
    assert_eq!(
        balances(h, declaring, opposing).await?,
        [opening[0] + prize - fee, opening[1] - prize - fee]
    );
    Ok(())
}
