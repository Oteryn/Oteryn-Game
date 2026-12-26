use super::super::fixture::{Harness, debug, fence, id, run};
use super::super::guild_bank_fixtures::{bank_seed, guild, query, transport::exchange};
use super::super::house_transfer_fixtures::RecoverySource;
use super::super::{
    Dependencies, TestResult, guild_wire_fixtures, item_mutation_receipt, prepare_current_session,
    reset,
};
use crate::domain::CharacterId;
use crate::durability::{
    fresh_admission::FreshAdmissionStore, guild::GuildResult, guild_chat_fixture as seed,
};
use crate::foundation::GameSessionState;
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::SelectedCapabilities,
    connection::{AdmittedSession, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority},
    item_fence_of,
    spell_premium_coordinator::SpellPremiumCoordinator,
};
use oteryn_protocol_oteryn::{CommandStatus, guild as guild_wire, guild_bank as bank, house};

#[test]
fn member_cannot_withdraw_or_disband_and_stale_leadership_preserves_roster() -> TestResult {
    threaded(
        "member_cannot_withdraw_or_disband_and_stale_leadership_preserves_roster",
        permissions,
    )
}

#[test]
fn lost_guild_bank_withdrawal_ack_replays_one_durable_debit() -> TestResult {
    threaded(
        "lost_guild_bank_withdrawal_ack_replays_one_durable_debit",
        lost_withdrawal,
    )
}

#[test]
fn lost_guild_bank_disband_ack_replays_on_authenticated_resume() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| lost_disband().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "guild bank disband resume scenario panicked")??;
    Ok(())
}

fn lost_disband() -> TestResult {
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "s03_disband_ack", true, false).await?;
        prepare_current_session(&h).await?;
        let recovery = RecoverySource::start(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let coordinator =
            SpellPremiumCoordinator::new(Default::default(), None, None, Some(h.root.clone()));
        let mut owner = deps.owner(&h, &authority);
        owner.evidence = &recovery.evidence;
        owner.premium_coordinator = Some(&coordinator);
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let store = FreshAdmissionStore::from_root(h.root.clone());
        let current = store.current_session(deps.admitted.game_session_id).await?;
        let item_fence = item_fence_of(current).ok_or("guild leader item fence")?;
        deps.bind_lease(item_fence).await?;
        let mut leader = deps.admitted;
        leader.first_entry = FirstEntryOutcome::Positioned;
        leader.item_fence = Some(item_fence);
        leader.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[
                guild_wire::CAPABILITY_GUILD_V1,
                bank::CAPABILITY_GUILD_BANK_V1,
            ],
        )
        .ok_or("guild bank capabilities")?;

        let name = "Recovery Guild";
        let g = guild(
            &owner,
            &mut leader,
            guild_wire::GuildIntent::Found { name: name.into() },
        )
        .await?
        .guild;
        let payload = bank::encode_guild_bank_intent(&bank::GuildBankIntent {
            guild: g,
            action: bank::GuildBankAction::Disband(name.into()),
        })
        .map_err(debug)?;
        let kind = bank::COMMAND_TYPE_GUILD_BANK_INTENT;
        let (lost, reference) = guild_wire_fixtures::commit_without_reply(
            &owner,
            leader,
            kind,
            &payload,
            &h.pool,
            "game_guild_operations",
        )
        .await?;
        let disband_receipts = || {
            sqlx::query_as::<_, (String, i16)>(
                "SELECT command_id::text,result FROM game_guild_operations
                 WHERE guild_id=encode($1,'hex')::uuid AND action=$2
                 ORDER BY command_id LIMIT 2",
            )
            .bind(g.as_slice())
            // GuildCommand::code is private to durability; 13 is its Disband action code.
            .bind(13_i16)
            .fetch_all(&h.pool)
        };
        let expected_receipts = [(
            reference.command_id().get().to_string(),
            GuildResult::Ok.code(),
        )];
        assert_eq!(disband_receipts().await?, expected_receipts);
        // The start is durable. The command lost its answer before the first cleanup step, so
        // the roster is left to the World pass.
        let (state, members): (i16, i64) = sqlx::query_as(
            "SELECT state,(SELECT count(*) FROM game_guild_members m WHERE m.guild_id=g.guild_id)
             FROM game_guilds g WHERE guild_id=encode($1,'hex')::uuid",
        )
        .bind(g.as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!((state, members), (3, 1));
        h.root.await_ready().await?;
        assert_eq!(
            owner
                .lose_control(lost, std::time::Duration::ZERO, None)
                .await,
            ControlLossResult::Recorded,
        );
        assert_eq!(
            store
                .current_session(lost.game_session_id)
                .await?
                .session_state(),
            GameSessionState::Reconnectable,
        );
        let (_, replay) = item_mutation_receipt::resume_replay_command(
            &owner,
            lost,
            reference,
            kind,
            &payload,
            leader.continuity.server_sequence,
        )
        .await?;
        assert_eq!(
            bank::decode_guild_bank_reply(&replay).map_err(debug)?,
            bank::GuildBankReply {
                code: 1,
                bank_balance: 0,
                guild_balance: 0,
                claim: 0,
                entries: Vec::new(),
                next: None,
                claims: Vec::new(),
                next_claim: None,
            },
        );
        assert_eq!(disband_receipts().await?, expected_receipts);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

fn threaded(name: &str, case: fn() -> TestResult) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || case().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "guild bank authority scenario panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn permissions() -> TestResult {
    scenario(false)
}

fn lost_withdrawal() -> TestResult {
    scenario(true)
}

fn scenario(lose_ack: bool) -> TestResult {
    run(async move |admin| {
        reset();
        let tag = if lose_ack {
            "s03_withdrawal_ack"
        } else {
            "s03_guild_permissions"
        };
        let h = Harness::create_with_admission_seed(admin, tag, true, false).await?;
        prepare_current_session(&h).await?;
        let member_character = CharacterId::from_bytes(seed::sid(90, 1)).map_err(debug)?;
        seed::historical_character(
            &h.pool,
            90,
            member_character,
            seed::sid(90, 2),
            id(42),
            "Bank Member",
        )
        .await?;
        let guest = seed::historical_session(&h.pool, 90, fence(1)?.item_fence()).await?;
        bank_seed::balance(&h, id(40), id(41), 1_000, 160).await?;
        bank_seed::balance(&h, seed::sid(90, 2), seed::sid(90, 1), 1_000, 180).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let coordinator =
            SpellPremiumCoordinator::new(Default::default(), None, None, Some(h.root.clone()));
        let recovery = if lose_ack {
            None
        } else {
            Some(super::super::house_transfer_fixtures::RecoverySource::start(&h).await?)
        };
        let mut owner = deps.owner(&h, &authority);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.premium_coordinator = Some(&coordinator);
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
        leader.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[
                guild_wire::CAPABILITY_GUILD_V1,
                bank::CAPABILITY_GUILD_BANK_V1,
                house::CAPABILITY_HOUSE_V1,
                house::CAPABILITY_GUILDHALL_V1,
            ],
        )
        .ok_or("guild capabilities")?;
        assert!(
            leader
                .continuity
                .selected_capabilities
                .contains(house::CAPABILITY_GUILDHALL_V1)
        );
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
        let mut member = AdmittedSession {
            game_session_id: guest.game_session_id,
            runtime_actor: Some(actor),
            item_fence: Some(guest),
            controller: None,
            ..leader
        };
        let name = "Authority Guild";
        let found = guild(
            &owner,
            &mut leader,
            guild_wire::GuildIntent::Found { name: name.into() },
        )
        .await?;
        let g = found.guild;
        guild(
            &owner,
            &mut leader,
            guild_wire::GuildIntent::Invite {
                guild: g,
                name: "Bank Member".into(),
            },
        )
        .await?;
        let joined = guild(
            &owner,
            &mut member,
            guild_wire::GuildIntent::Join { guild: g },
        )
        .await?;
        let deposit =
            bank_command(&owner, &mut leader, g, bank::GuildBankAction::Deposit(500)).await?;
        assert_eq!(
            (deposit.code, deposit.bank_balance, deposit.guild_balance),
            (1, 500, 500)
        );

        if lose_ack {
            let withdraw = bank::encode_guild_bank_intent(&bank::GuildBankIntent {
                guild: g,
                action: bank::GuildBankAction::Withdraw(100),
            })
            .map_err(debug)?;
            let replay = guild_wire_fixtures::lost_ack(
                &owner,
                leader,
                bank::COMMAND_TYPE_GUILD_BANK_INTENT,
                &withdraw,
                &h.pool,
                "game_guild_bank_operations",
            )
            .await?;
            let result = bank::decode_guild_bank_reply(&replay).map_err(debug)?;
            assert_eq!(
                (result.code, result.bank_balance, result.guild_balance),
                (1, 600, 400)
            );
            let debits: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_guild_bank_entries WHERE kind='GUILD_WITHDRAW'",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(debits, 1);
        } else {
            let before = bank_seed::financial_snapshot(&h).await?;
            let roster_before = roster(&h, g).await?;
            // Tibia manual 5.8.2: https://www.tibia.com/gameguides/?section=guilds&subtopic=manual
            let withdraw =
                bank_command(&owner, &mut member, g, bank::GuildBankAction::Withdraw(100)).await?;
            assert_eq!(withdraw.code, 2);
            let disband = bank_command(
                &owner,
                &mut member,
                g,
                bank::GuildBankAction::Disband(name.into()),
            )
            .await?;
            assert_eq!(disband.code, 2);
            assert_eq!(bank_seed::financial_snapshot(&h).await?, before);
            assert_eq!(roster(&h, g).await?, roster_before);
            let joined_revision = joined.revision.ok_or("joined roster revision")?;
            let promoted = guild(
                &owner,
                &mut leader,
                guild_wire::GuildIntent::SetRank {
                    guild: g,
                    character: *member_character.as_bytes(),
                    level: 2,
                    expected_revision: joined_revision,
                },
            )
            .await?;
            let roster_before_stale = roster(&h, g).await?;
            let leadership = house::encode_guildhall_leadership(house::GuildhallLeadershipIntent {
                guild: g,
                successor: *member_character.as_bytes(),
                expected_revision: joined_revision,
            })
            .map_err(debug)?;
            let id = leader.continuity.next_command_id;
            let (status, bytes) = exchange(
                &owner,
                &mut leader,
                id,
                house::COMMAND_TYPE_GUILDHALL_LEADERSHIP,
                &leadership,
            )
            .await?;
            assert_eq!(status, CommandStatus::Accepted);
            let refused = guild_wire::decode_guild_intent_result(&bytes).map_err(debug)?;
            assert_eq!(
                (refused.code, refused.guild, refused.revision),
                (13, g, promoted.revision)
            );
            assert_eq!(roster(&h, g).await?, roster_before_stale);
            assert_eq!(bank_seed::financial_snapshot(&h).await?, before);
            let withdrawal =
                bank_command(&owner, &mut member, g, bank::GuildBankAction::Withdraw(100)).await?;
            assert_eq!(
                (
                    withdrawal.code,
                    withdrawal.bank_balance,
                    withdrawal.guild_balance
                ),
                (1, 1_100, 400)
            );
            let ledger = query(&owner, &mut member, g).await?;
            assert_eq!(
                ledger
                    .entries
                    .iter()
                    .map(|entry| (entry.kind, entry.amount, entry.after))
                    .collect::<Vec<_>>(),
                [(2, 100, 400), (1, 500, 500)]
            );

            let transfer = house::encode_guildhall_leadership(house::GuildhallLeadershipIntent {
                guild: g,
                successor: *member_character.as_bytes(),
                expected_revision: promoted.revision.ok_or("promoted revision")?,
            })
            .map_err(debug)?;
            let ordinal = leader.continuity.next_command_id;
            let (status, payload) = exchange(
                &owner,
                &mut leader,
                ordinal,
                house::COMMAND_TYPE_GUILDHALL_LEADERSHIP,
                &transfer,
            )
            .await?;
            assert_eq!(status, CommandStatus::Accepted);
            assert_eq!(
                guild_wire::decode_guild_intent_result(&payload)
                    .map_err(debug)?
                    .code,
                1
            );
            let ranks: Vec<i16> = sqlx::query_scalar(
                "SELECT rank_level FROM game_guild_members
                WHERE guild_id=encode($1,'hex')::uuid ORDER BY character_id",
            )
            .bind(g.as_slice())
            .fetch_all(&h.pool)
            .await?;
            assert_eq!(ranks, [2, 1]);

            // A vice can withdraw. A former leader's generation-one request must still
            // fail once a replacement connection owns the same GameSession.
            let before_resume = leader;
            assert_eq!(
                owner
                    .lose_control(leader, std::time::Duration::ZERO, None)
                    .await,
                crate::gameplay_transport::connection::ControlLossResult::Recorded,
            );
            let token = super::super::house_transfer_fixtures::RecoverySource::token(92)?;
            let mut resumed = super::super::house_transfer_fixtures::resume_same_session(
                &owner,
                leader.game_session_id,
                &token,
                92,
                leader.continuity.selected_capabilities.as_slice(),
            )
            .await?;
            assert_eq!(resumed.game_session_id, before_resume.game_session_id);
            assert_eq!(
                resumed.continuity.connection_generation,
                before_resume.continuity.connection_generation + 1
            );
            let funds = bank_seed::financial_snapshot(&h).await?;
            let bytes = bank::encode_guild_bank_intent(&bank::GuildBankIntent {
                guild: g,
                action: bank::GuildBankAction::Withdraw(50),
            })
            .map_err(debug)?;
            let stale = owner
                .guild_command(
                    before_resume,
                    before_resume.continuity.next_command_id,
                    bank::COMMAND_TYPE_GUILD_BANK_INTENT,
                    &bytes,
                )
                .await;
            assert!(matches!(
                stale,
                crate::gameplay_transport::guild_intent::GuildReply::Rejected
            ));
            assert_eq!(bank_seed::financial_snapshot(&h).await?, funds);
            let paid =
                bank_command(&owner, &mut resumed, g, bank::GuildBankAction::Withdraw(50)).await?;
            assert_eq!(
                (paid.code, paid.bank_balance, paid.guild_balance),
                (1, 550, 350)
            );
        }

        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn bank_command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: &mut AdmittedSession,
    guild: [u8; 16],
    action: bank::GuildBankAction,
) -> TestResult<bank::GuildBankReply> {
    let payload =
        bank::encode_guild_bank_intent(&bank::GuildBankIntent { guild, action }).map_err(debug)?;
    let id = session.continuity.next_command_id;
    let (status, bytes) = exchange(
        owner,
        session,
        id,
        bank::COMMAND_TYPE_GUILD_BANK_INTENT,
        &payload,
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    bank::decode_guild_bank_reply(&bytes).map_err(debug)
}

async fn roster(h: &Harness, guild: [u8; 16]) -> TestResult<String> {
    Ok(sqlx::query_scalar(
        "SELECT jsonb_build_array(to_jsonb(g), (SELECT jsonb_agg(to_jsonb(m) ORDER BY character_id)
         FROM game_guild_members m WHERE m.guild_id=g.guild_id))::text
         FROM game_guilds g WHERE guild_id=encode($1,'hex')::uuid",
    )
    .bind(guild.as_slice())
    .fetch_one(&h.pool)
    .await?)
}
