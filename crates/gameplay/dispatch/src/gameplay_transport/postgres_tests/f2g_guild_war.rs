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
    Picker,
}

#[test]
fn f2g_accepted_war_scores_and_settles_before_server_save() -> TestResult {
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

#[test]
fn f2g_guild_war_picker_lists_server_guilds_and_wars() -> TestResult {
    item_look_fixtures::large_stack(|| scenario(Case::Picker))
}

fn scenario(case: Case) -> TestResult {
    run(async move |admin| {
        reset();
        let tag = match case {
            Case::AcceptedWar => "f2g_accepted_war",
            Case::V1 => "f2g_war_v1",
            Case::BankHistory => "f2g_war_history",
            Case::Picker => "f2g_war_picker",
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
        if !matches!(case, Case::V1)
            && owner
                .offered_capabilities()
                .iter()
                .any(|offer| offer.id == ESCROW_CAPABILITY)
        {
            caps.push(ESCROW_CAPABILITY);
        }
        leader.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &caps)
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
        for (session, guild, account, character, tag) in [
            (&mut leader, declaring, id(40), id(41), 160),
            (&mut opponent, opposing, opponent_account, opponent_id, 180),
        ] {
            guild_bank_fixtures::bank_seed::balance(&h, account, character, 20_000, tag).await?;
            assert_eq!(
                bank_action(
                    &owner,
                    session,
                    guild,
                    bank::GuildBankAction::Deposit(DEPOSIT)
                )
                .await?
                .code,
                1,
            );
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
                let (state, frags, balance): (i16, i32, i64) = sqlx::query_as(
                    "SELECT w.state,w.opposing_frags,b.balance FROM game_guild_wars w
                     JOIN game_guild_bank_balances b ON b.guild_id=w.declaring_guild
                     WHERE w.war_id=encode($1,'hex')::uuid",
                )
                .bind(war.as_slice())
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(
                    (state, frags, u64::try_from(balance)?),
                    (3, 1, DEPOSIT - fee - u64::from(stake) / 10)
                );
            } else {
                if matches!(case, Case::Picker) {
                    let command_id = leader.continuity.next_command_id;
                    let (status, bytes) = guild_wire_fixtures::exchange(
                        &owner,
                        &mut leader,
                        command_id,
                        war::COMMAND_TYPE_GUILD_WAR_LIST,
                        &[],
                    )
                    .await?;
                    assert_eq!(status, CommandStatus::Accepted);
                    let list = war::decode_guild_war_list(&bytes).map_err(debug)?;
                    assert!(list.guilds.iter().any(|entry| {
                        entry.guild == opposing && entry.name == "Opposing Guild"
                    }));
                    assert!(list.wars.iter().any(|entry| {
                        entry.war == war
                            && entry.opponent == opposing
                            && entry.opponent_name == "Opposing Guild"
                    }));
                }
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
                    history
                        .entries
                        .iter()
                        .map(|entry| entry.war_id)
                        .collect::<Vec<_>>(),
                    [Some(war), Some(war), None]
                );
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
