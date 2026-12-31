use super::fixture::{Harness, debug, fence, id, run};
use super::{
    Dependencies, TestResult, guild_bank_fixtures, guild_wire_fixtures, item_look_fixtures,
    prepare_current_session, reset,
};
use crate::domain::{CharacterId, guild::GuildId};
use crate::durability::guild_chat_fixture as seed;
use crate::durability::pvp_death_consequences::{PvpContributorKind, PvpDeathContributor};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority,
};
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use oteryn_protocol_oteryn::{CommandStatus, guild_bank as bank, guild_war as war};

const ESCROW_CAPABILITY: u32 = 723;
const DEPOSIT: u64 = 10_000;

#[derive(Clone, Copy)]
enum Case {
    AcceptedWar,
    V1,
    BankHistory,
    CancelBeforeSave(Cancellation),
    LostAck,
}

#[derive(Clone, Copy)]
struct Cancellation {
    opening: u64,
    frags: (i32, i32),
    by_worker: bool,
    outcome: Settlement,
}

#[derive(Clone, Copy)]
enum Settlement {
    Refund,
    EarnedPayout,
    ZeroStake,
}

#[test]
fn p0_disband_preserves_earned_pre_save_war_payout() -> TestResult {
    item_look_fixtures::large_stack(|| disband_after_acceptance(Settlement::EarnedPayout, (10, 0)))
}

#[test]
fn p0_zero_stake_disband_waits_for_fee_refund() -> TestResult {
    item_look_fixtures::large_stack(|| disband_after_acceptance(Settlement::ZeroStake, (0, 0)))
}

fn disband_after_acceptance(outcome: Settlement, frags: (i32, i32)) -> TestResult {
    scenario(Case::CancelBeforeSave(Cancellation {
        opening: DEPOSIT,
        frags,
        by_worker: true,
        outcome,
    }))
}

#[test]
fn guild_war_recovers_lost_ack_postgres() -> TestResult {
    item_look_fixtures::large_stack(|| scenario(Case::LostAck))
}

#[test]
fn f2g_leader_cancel_before_save_refunds_both_reserves() -> TestResult {
    check_cancellation_refunds(false)
}

#[test]
fn f2g_worker_cancel_before_save_refunds_both_reserves() -> TestResult {
    check_cancellation_refunds(true)
}

fn check_cancellation_refunds(by_worker: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let failures: Vec<_> = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            [
                (50_000, (3, 2)),
                (50_000, (2, 3)),
                (50_000, (2, 2)),
                (10_000, (0, 0)),
            ]
            .into_iter()
            .filter_map(|(opening, frags)| {
                scenario(Case::CancelBeforeSave(Cancellation {
                    opening,
                    frags,
                    by_worker,
                    outcome: Settlement::Refund,
                }))
                .err()
                .map(|error| format!("opening {opening}, score {frags:?}: {error}"))
            })
            .collect()
        })?
        .join()
        .map_err(|_| "pre-save cancellation test panicked")?;
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

#[test]
fn f2g_accepted_war_scores_and_refunds_on_pre_save_disband() -> TestResult {
    item_look_fixtures::large_stack(|| scenario(Case::AcceptedWar))
}

#[test]
fn f2g_guild_war_v1_rejects_extension_encodings() -> TestResult {
    item_look_fixtures::large_stack(|| scenario(Case::V1))
}

#[test]
fn f2g_guild_bank_history_lists_war_reserve_and_settlement() -> TestResult {
    item_look_fixtures::large_stack(|| scenario(Case::BankHistory))
}

fn scenario(case: Case) -> TestResult {
    run(async move |admin| {
        reset();
        let tag = match case {
            Case::AcceptedWar => "f2g_accepted_war",
            Case::V1 => "f2g_war_v1",
            Case::LostAck => "f2g_war_lost_ack",
            Case::BankHistory => "f2g_war_history",
            Case::CancelBeforeSave(_) => "f2g_war_cancel_before_save",
        };
        let h = Harness::create_with_admission_seed(admin, tag, true, false).await?;
        prepare_current_session(&h).await?;
        let opponent_id = seed::sid(90, 1);
        let opponent_account = seed::sid(90, 2);
        let opponent_character = CharacterId::from_bytes(opponent_id).map_err(debug)?;
        seed::historical_character(
            &h.pool,
            90,
            opponent_character,
            opponent_account,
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
            opponent_account,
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
            .map_err(debug)?;
        super::fixture::pvp_source_death_fixture::seed_root(&h.pool, 41, 60, 42).await?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        let actor = {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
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
        let (current, _) =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?;
        let mut leader = deps.admitted;
        leader.first_entry = FirstEntryOutcome::Positioned;
        leader.item_fence = item_fence_of(current);
        let mut caps = vec![bank::CAPABILITY_GUILD_BANK_V1, war::CAPABILITY_GUILD_WAR_V1];
        if matches!(case, Case::AcceptedWar) {
            caps.insert(0, oteryn_protocol_oteryn::guild::CAPABILITY_GUILD_V1);
        }
        if !matches!(case, Case::V1)
            && owner
                .offered_capabilities()
                .iter()
                .any(|offer| offer.id == ESCROW_CAPABILITY)
        {
            caps.push(ESCROW_CAPABILITY);
        }
        leader.continuity.selected_capabilities = if matches!(case, Case::CancelBeforeSave(_)) {
            caps.push(war::CAPABILITY_GUILD_WAR_STAKES_V1);
            crate::gameplay_transport::connection::fresh_capability_selection(&owner, &caps).await
        } else {
            SelectedCapabilities::select(owner.offered_capabilities(), &caps)
        }
        .ok_or("guild war capabilities were not offered")?;
        let mut opponent = AdmittedSession {
            game_session_id: guest.game_session_id,
            runtime_actor: Some(actor),
            item_fence: Some(guest),
            controller: None,
            ..leader
        };
        let declaring = *declaring.as_bytes();
        let opposing = *opposing.as_bytes();
        let deposit = match case {
            Case::CancelBeforeSave(cancellation) => cancellation.opening,
            _ => DEPOSIT,
        };
        for (session, guild, account, character, tag) in [
            (&mut leader, declaring, id(40), id(41), 160),
            (&mut opponent, opposing, opponent_account, opponent_id, 180),
        ] {
            guild_bank_fixtures::bank_seed::balance(
                &h,
                account,
                character,
                i64::try_from(deposit)? + 10_000,
                tag,
            )
            .await?;
            assert_eq!(
                bank_action(
                    &owner,
                    session,
                    guild,
                    bank::GuildBankAction::Deposit(deposit)
                )
                .await?
                .code,
                1,
            );
        }
        if let Case::CancelBeforeSave(cancellation) = case {
            let result = cancel_before_save(
                &h,
                &owner,
                &mut leader,
                &mut opponent,
                [declaring, opposing],
                cancellation,
            )
            .await;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            return result;
        }
        let fee: u64 = u64::try_from(
            sqlx::query_scalar::<_, i64>("SELECT game_war_fee()")
                .fetch_one(&h.pool)
                .await?,
        )?;
        let stake = u32::try_from(2 * fee)?;
        let staked = war::GuildWarIntent::DeclareStaked {
            opponent: opposing,
            frag_limit: 10,
            duration_days: 7,
            stake_gold: stake,
        };
        if matches!(case, Case::LostAck) {
            let wire = war::encode_guild_war_intent(&staked).map_err(debug)?;
            let (lost, reference) = guild_wire_fixtures::commit_without_reply(
                &owner,
                leader,
                war::COMMAND_TYPE_GUILD_WAR_INTENT,
                &wire,
                &h.pool,
                "game_guild_war_commands",
            )
            .await?;
            super::maintain_ready(owner.root).await?;
            let held =
                crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())?;
            let ingress = &owner.states.command_ingress;
            assert!(ingress.pending_reconciliation(reference));
            assert_eq!(owner.recover_pending_use_receipt(&lost).await, None);
            assert!(
                ingress.pending_reconciliation(reference),
                "a busy read must leave the committed command outstanding",
            );
            held.run(|_, _| Box::pin(async { Ok(()) })).await?;
            let (_, reply) = super::item_mutation_receipt::recover(&owner, lost, reference).await?;
            assert_eq!(war::decode_guild_war_result(&reply).map_err(debug)?.code, 1);
            let effects: (i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM game_guild_war_commands),
                        (SELECT balance FROM game_guild_bank_balances WHERE guild_id=encode($1,'hex')::uuid)"
            ).bind(declaring.as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(effects, (1, i64::try_from(DEPOSIT - fee - u64::from(stake))?));
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if matches!(case, Case::V1) {
            assert_eq!(
                war_command(&owner, &mut leader, staked).await?.0,
                CommandStatus::Rejected
            );
            let (status, reply) = war_command(
                &owner,
                &mut leader,
                war::GuildWarIntent::Declare {
                    opponent: opposing,
                    frag_limit: 10,
                    duration_days: 7,
                },
            )
            .await?;
            assert_eq!(status, CommandStatus::Accepted);
            let war = war::decode_guild_war_result(&reply).map_err(debug)?.war;
            assert_eq!(
                war_command(&owner, &mut opponent, war::GuildWarIntent::Refuse { war })
                    .await?
                    .0,
                CommandStatus::Rejected
            );
            assert_eq!(
                war_command(&owner, &mut leader, war::GuildWarIntent::Cancel { war })
                    .await?
                    .0,
                CommandStatus::Rejected
            );
            assert_eq!(
                war_command(&owner, &mut opponent, war::GuildWarIntent::Accept { war })
                    .await?
                    .0,
                CommandStatus::Accepted
            );
        } else {
            let (status, reply) = war_command(&owner, &mut leader, staked).await?;
            assert_eq!(status, CommandStatus::Accepted);
            let war = war::decode_guild_war_result(&reply).map_err(debug)?.war;
            if matches!(case, Case::AcceptedWar) {
                assert_eq!(
                    war_command(&owner, &mut opponent, war::GuildWarIntent::Accept { war })
                        .await?
                        .0,
                    CommandStatus::Accepted
                );
                let recruit = CharacterId::from_bytes(seed::sid(91, 1)).map_err(debug)?;
                seed::historical_character(
                    &h.pool,
                    91,
                    recruit,
                    seed::sid(91, 2),
                    id(42),
                    "War Recruit",
                )
                .await?;
                let invite = oteryn_protocol_oteryn::guild::encode_guild_intent(
                    &oteryn_protocol_oteryn::guild::GuildIntent::Invite {
                        guild: declaring,
                        name: "War Recruit".into(),
                    },
                )
                .map_err(debug)?;
                let next = leader.continuity.next_command_id;
                let (_, reply) = guild_wire_fixtures::exchange(
                    &owner,
                    &mut leader,
                    next,
                    oteryn_protocol_oteryn::guild::COMMAND_TYPE_GUILD_INTENT,
                    &invite,
                )
                .await?;
                assert_eq!(
                    oteryn_protocol_oteryn::guild::decode_guild_intent_result(&reply)
                        .map_err(debug)?
                        .code,
                    2,
                    "an active war forbids new invitations"
                );
                score_death(&h, &owner, opponent_character).await?;
                assert_eq!(
                    bank_action(
                        &owner,
                        &mut opponent,
                        opposing,
                        bank::GuildBankAction::Disband("Opposing Guild".into())
                    )
                    .await?
                    .code,
                    1,
                );
                h.root
                    .finish_due_guild_wars(&authority, &h.node, leader.world_id)
                    .await?;
                let (state, reason, frags, balance): (i16, i16, i32, i64) = sqlx::query_as(
                    "SELECT w.state,w.ended_reason,w.opposing_frags,b.balance FROM game_guild_wars w
                     JOIN game_guild_bank_balances b ON b.guild_id=w.declaring_guild
                     WHERE w.war_id=encode($1,'hex')::uuid",
                )
                .bind(war.as_slice())
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(
                    (state, reason, frags, u64::try_from(balance)?),
                    (3, 4, 1, DEPOSIT)
                );
            } else {
                assert_eq!(
                    war_command(&owner, &mut opponent, war::GuildWarIntent::Refuse { war })
                        .await?
                        .0,
                    CommandStatus::Accepted
                );
                let history = guild_bank_fixtures::query(&owner, &mut leader, declaring).await?;
                let reserve = fee + u64::from(stake);
                let changes: Vec<_> = history
                    .entries
                    .iter()
                    .map(|e| (e.ordinal, e.amount, e.before, e.after))
                    .collect();
                assert_eq!(
                    changes,
                    [
                        (3, reserve, DEPOSIT - reserve, DEPOSIT),
                        (2, reserve, DEPOSIT, DEPOSIT - reserve),
                        (1, DEPOSIT, 0, DEPOSIT),
                    ]
                );
                assert_eq!(
                    war_command(&owner, &mut leader, staked).await?.0,
                    CommandStatus::Rejected
                );
                let reverse = war::GuildWarIntent::DeclareStaked {
                    opponent: declaring,
                    frag_limit: 10,
                    duration_days: 7,
                    stake_gold: stake,
                };
                assert_eq!(
                    war_command(&owner, &mut opponent, reverse).await?.0,
                    CommandStatus::Rejected
                );
                sqlx::query("UPDATE game_guild_wars SET ends_at=ends_at-604800000 WHERE war_id=encode($1,'hex')::uuid")
                    .bind(war.as_slice()).execute(&h.pool).await?;
                let (status, bytes) = war_command(&owner, &mut leader, staked).await?;
                assert_eq!(status, CommandStatus::Accepted);
                let expired = war::decode_guild_war_result(&bytes).map_err(debug)?.war;
                sqlx::query("UPDATE game_guild_wars SET declared_at=declared_at-604800000 WHERE war_id=encode($1,'hex')::uuid")
                    .bind(expired.as_slice()).execute(&h.pool).await?;
                assert_eq!(
                    war_command(
                        &owner,
                        &mut opponent,
                        war::GuildWarIntent::Accept { war: expired }
                    )
                    .await?
                    .0,
                    CommandStatus::Rejected
                );
                h.root
                    .finish_due_guild_wars(&authority, &h.node, leader.world_id)
                    .await?;
                let (state, balance): (i16, i64) = sqlx::query_as(
                    "SELECT w.state,b.balance FROM game_guild_wars w
                     JOIN game_guild_bank_balances b ON b.guild_id=w.declaring_guild
                     WHERE w.war_id=encode($1,'hex')::uuid",
                )
                .bind(expired.as_slice())
                .fetch_one(&h.pool)
                .await?;
                assert_eq!((state, u64::try_from(balance)?), (3, DEPOSIT));
            }
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn war_command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: &mut AdmittedSession,
    intent: war::GuildWarIntent,
) -> TestResult<(CommandStatus, Vec<u8>)> {
    guild_wire_fixtures::exchange(
        owner,
        session,
        session.continuity.next_command_id,
        war::COMMAND_TYPE_GUILD_WAR_INTENT,
        &war::encode_guild_war_intent(&intent).map_err(debug)?,
    )
    .await
}

async fn bank_action(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: &mut AdmittedSession,
    guild: [u8; 16],
    action: bank::GuildBankAction,
) -> TestResult<bank::GuildBankReply> {
    let (status, bytes) = guild_bank_fixtures::transport::exchange(
        owner,
        session,
        session.continuity.next_command_id,
        bank::COMMAND_TYPE_GUILD_BANK_INTENT,
        &bank::encode_guild_bank_intent(&bank::GuildBankIntent { guild, action }).map_err(debug)?,
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    bank::decode_guild_bank_reply(&bytes).map_err(debug)
}

async fn score_death(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    killer: CharacterId,
) -> TestResult {
    const TAG: u8 = 212;
    sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid) ON CONFLICT DO NOTHING")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_character_pvp_ledger(victim_character_id,contributor_character_id,buckets,last_at,compact,compact_kind) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'[]',clock_timestamp(),true,1)")
        .bind(id(41).as_slice()).bind(killer.as_bytes().as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_character_pvp_harm(game_session_id,command_id,ordinal,victim,attacker,binding,damage,unjustified) VALUES(encode($1,'hex')::uuid,$2,0,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5,100,false)")
        .bind(id(50).as_slice()).bind(i64::from(TAG)).bind(id(41).as_slice()).bind(killer.as_bytes().as_slice()).bind([TAG;32].as_slice()).execute(&h.pool).await?;
    let mut request = crate::gameplay_transport::death_ml_loss_postgres::death(TAG)?;
    request.pvp_contributors = vec![PvpDeathContributor {
        character_id: killer,
        kind: PvpContributorKind::Damage,
        unjustified: false,
    }];
    let mut current = fence(1)?;
    current.character_lease_generation = 2;
    owner
        .settle_source_player_death(current, request, None, None)
        .await
        .map_err(debug)?;
    Ok(())
}

async fn cancel_before_save(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    leader: &mut AdmittedSession,
    opponent: &mut AdmittedSession,
    [declaring, opposing]: [[u8; 16]; 2],
    cancellation: Cancellation,
) -> TestResult {
    let opening = i64::try_from(cancellation.opening)?;
    let stakes = if matches!(cancellation.outcome, Settlement::ZeroStake) {
        war::GuildWarStakes { declaring: 0, opposing: 0 }
    } else {
        war::GuildWarStakes { declaring: 2_000, opposing: 3_000 }
    };
    let (status, reply) = war_command(
        owner,
        leader,
        war::GuildWarIntent::DeclareWithStakes {
            opponent: opposing,
            frag_limit: 10,
            duration_days: 7,
            stakes,
        },
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    let war = war::decode_guild_war_result(&reply).map_err(debug)?.war;
    let (status, _) = war_command(owner, opponent, war::GuildWarIntent::Accept { war }).await?;
    assert_eq!(status, CommandStatus::Accepted);

    let balances =
        || {
            sqlx::query_as::<_, (i64, i64)>(
        "SELECT d.balance,o.balance FROM game_guild_bank_balances d,game_guild_bank_balances o
         WHERE d.guild_id=encode($1,'hex')::uuid AND o.guild_id=encode($2,'hex')::uuid",
    ).bind(declaring.as_slice()).bind(opposing.as_slice()).fetch_one(&h.pool)
        };
    let fee: i64 = sqlx::query_scalar("SELECT game_war_fee()")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(
        balances().await?,
        (
            opening - i64::from(stakes.declaring) - fee,
            opening - i64::from(stakes.opposing) - fee,
        )
    );
    let (declaring_frags, opposing_frags) = cancellation.frags;
    let scored = sqlx::query(
        "UPDATE game_guild_wars w SET declaring_frags=$2,opposing_frags=$3
         WHERE war_id=encode($1,'hex')::uuid AND state=1 AND accepted_reset_epoch>=coalesce(
            (SELECT reset_epoch FROM game_world_reset_active WHERE world_id=w.world_id),0)",
    )
    .bind(war.as_slice())
    .bind(declaring_frags)
    .bind(opposing_frags)
    .execute(&h.pool)
    .await?;
    assert_eq!(scored.rows_affected(), 1);
    assert_eq!(
        bank_action(
            owner,
            opponent,
            opposing,
            bank::GuildBankAction::Disband("Opposing Guild".into())
        )
        .await?
        .code,
        1
    );
    let guild_state: i16 =
        sqlx::query_scalar("SELECT state FROM game_guilds WHERE guild_id=encode($1,'hex')::uuid")
            .bind(opposing.as_slice())
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(guild_state, 3);

    if matches!(cancellation.outcome, Settlement::ZeroStake) {
        let claim: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_guild_disband_claims WHERE guild_id=encode($1,'hex')::uuid)")
            .bind(opposing.as_slice()).fetch_one(&h.pool).await?;
        assert!(!claim, "a disband cannot pay out before the accepted war returns its held fee");
    }
    let earned = matches!(cancellation.outcome, Settlement::EarnedPayout);
    if cancellation.by_worker {
        assert_eq!(
            h.root
                .finish_due_guild_wars(owner.character, &h.node, leader.world_id)
                .await?,
            usize::from(earned)
        );
    } else {
        let (status, _) = war_command(owner, leader, war::GuildWarIntent::Cancel { war }).await?;
        assert_eq!(status, CommandStatus::Accepted);
    }
    let outcome: (i16, i16, i32, i32) = sqlx::query_as(
        "SELECT state,ended_reason,declaring_frags,opposing_frags FROM game_guild_wars
         WHERE war_id=encode($1,'hex')::uuid",
    )
    .bind(war.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(outcome, (3, if earned { 1 } else { 4 }, declaring_frags, opposing_frags));
    let actual = balances().await?;
    if earned {
        assert_eq!(actual, (opening - fee + i64::from(stakes.opposing), opening - fee - i64::from(stakes.opposing)));
        return Ok(());
    }
    if actual != (opening, opening) {
        return Err(format!("expected ({opening}, {opening}), got {actual:?}").into());
    }
    if matches!(cancellation.outcome, Settlement::ZeroStake) {
        use crate::durability::guild::{GuildDisbandJobRequest, GuildDisbandOutcome};
        let job = GuildDisbandJobRequest {
            world_id: leader.world_id,
            guild_id: GuildId::from_bytes(opposing).map_err(debug)?,
        };
        assert_eq!(
            h.root.advance_guild_disband(owner.character, &h.node, job.clone()).await?,
            GuildDisbandOutcome::Advanced { step: 1, removed: 0 },
        );
        let _ = h.root.advance_guild_disband(owner.character, &h.node, job).await?;
        let payout: (i64, i64) = sqlx::query_as(
            "SELECT count(*),coalesce(sum(amount),0)::bigint FROM game_guild_bank_operations
             WHERE guild_id=encode($1,'hex')::uuid AND kind='GUILD_DISBAND_PAYOUT'"
        ).bind(opposing.as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(payout, (1, opening));
        assert_eq!(balances().await?, (opening, 0));
    }
    eprintln!(
        "POSTGRES_CASE_COMPLETED opening {opening}, score {declaring_frags}-{opposing_frags}, restored {actual:?}"
    );
    Ok(())
}
