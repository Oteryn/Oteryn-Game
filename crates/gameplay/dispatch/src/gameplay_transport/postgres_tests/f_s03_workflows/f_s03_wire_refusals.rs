use super::super::fixture::{Harness, debug, id, run};
use super::super::guild_bank_fixtures::{bank_seed, transport::exchange};
use super::super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::domain::{CharacterId, guild::GuildId};
use crate::durability::{fresh_admission::FreshAdmissionStore, guild_chat_fixture as seed};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
    item_fence_of,
};
use oteryn_protocol_oteryn::{CommandStatus, guild_bank as bank, guild_war as war};
use seed::sid;

#[test]
fn malformed_and_unnegotiated_guild_bank_and_war_commands_are_rejected() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "guild wire refusal scenario panicked")??;
    eprintln!(
        "POSTGRES_CASE_COMPLETED malformed_and_unnegotiated_guild_bank_and_war_commands_are_rejected"
    );
    Ok(())
}

fn scenario() -> TestResult {
    run(|admin| async move {
        reset();
        let h =
            Harness::create_with_admission_seed(admin, "s03_wire_refusals", true, false).await?;
        prepare_current_session(&h).await?;
        let actor = CharacterId::from_bytes(id(41)).map_err(debug)?;
        let rival = CharacterId::from_bytes(sid(90, 1)).map_err(debug)?;
        seed::historical_character(&h.pool, 90, rival, sid(90, 2), id(42), "War Opponent").await?;
        let mut roster = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *roster)
            .await?;
        for (guild, name, leader, account) in [
            (sid(80, 3), "Declaring Guild", actor, id(40)),
            (sid(90, 3), "Opposing Guild", rival, sid(90, 2)),
        ] {
            seed::initial_guild_on_connection(
                &mut roster,
                GuildId::from_bytes(guild).map_err(debug)?,
                id(42),
                name,
                leader,
                account,
            )
            .await?;
        }
        roster.commit().await?;
        bank_seed::balance(&h, id(40), id(41), 30_000, 160).await?;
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
        let mut session = deps.admitted;
        session.first_entry = FirstEntryOutcome::Positioned;
        session.item_fence = item_fence_of(current);

        let bank_query = bank::encode_guild_bank_query(&bank::GuildBankQuery {
            guild: Some(sid(80, 3)),
            before: None,
            after_claim: None,
        })
        .map_err(debug)?;
        let bank_intent = bank::encode_guild_bank_intent(&bank::GuildBankIntent {
            guild: sid(80, 3),
            action: bank::GuildBankAction::Deposit(1),
        })
        .map_err(debug)?;
        let declare = war::encode_guild_war_intent(&war::GuildWarIntent::Declare {
            opponent: sid(90, 3),
            frag_limit: 10,
            duration_days: 7,
        })
        .map_err(debug)?;
        let staked = war::encode_guild_war_intent(&war::GuildWarIntent::DeclareStaked {
            opponent: sid(90, 3),
            frag_limit: 10,
            duration_days: 7,
            stake_gold: 500,
        })
        .map_err(debug)?;
        let two_stakes = war::encode_guild_war_intent(&war::GuildWarIntent::DeclareWithStakes {
            opponent: sid(90, 3),
            frag_limit: 10,
            duration_days: 7,
            stakes: war::GuildWarStakes {
                declaring: 500,
                opposing: 750,
            },
        })
        .map_err(debug)?;
        let bank_cap = bank::CAPABILITY_GUILD_BANK_V1;
        session.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[bank_cap])
                .ok_or("bank capability")?;
        let funding = bank::encode_guild_bank_intent(&bank::GuildBankIntent {
            guild: sid(80, 3),
            action: bank::GuildBankAction::Deposit(20_000),
        })
        .map_err(debug)?;
        let command_id = session.continuity.next_command_id;
        let (status, reply) = exchange(
            &owner,
            &mut session,
            command_id,
            bank::COMMAND_TYPE_GUILD_BANK_INTENT,
            &funding,
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        let reply = bank::decode_guild_bank_reply(&reply).map_err(debug)?;
        assert_eq!(
            (reply.code, reply.bank_balance, reply.guild_balance),
            (1, 10_000, 20_000)
        );
        let before = bank_seed::financial_snapshot(&h).await?;
        let war_cap = war::CAPABILITY_GUILD_WAR_V1;
        let escrow_cap = war::CAPABILITY_GUILD_WAR_ESCROW_V1;
        let cases: &[(&str, &[u32], u32, &[u8])] = &[
            (
                "bank query without capability",
                &[],
                bank::COMMAND_TYPE_GUILD_BANK_QUERY,
                &bank_query,
            ),
            (
                "bank intent without capability",
                &[],
                bank::COMMAND_TYPE_GUILD_BANK_INTENT,
                &bank_intent,
            ),
            (
                "malformed bank query",
                &[bank_cap],
                bank::COMMAND_TYPE_GUILD_BANK_QUERY,
                &[0xff],
            ),
            (
                "malformed bank intent",
                &[bank_cap],
                bank::COMMAND_TYPE_GUILD_BANK_INTENT,
                &[0xff],
            ),
            (
                "war without capability",
                &[],
                war::COMMAND_TYPE_GUILD_WAR_INTENT,
                &declare,
            ),
            (
                "malformed war",
                &[war_cap],
                war::COMMAND_TYPE_GUILD_WAR_INTENT,
                &[0xff],
            ),
            (
                "stake without escrow capability",
                &[war_cap],
                war::COMMAND_TYPE_GUILD_WAR_INTENT,
                &staked,
            ),
            (
                "two stakes without stakes capability",
                &[war_cap, escrow_cap],
                war::COMMAND_TYPE_GUILD_WAR_INTENT,
                &two_stakes,
            ),
        ];
        for &(label, capabilities, kind, payload) in cases {
            session.continuity.selected_capabilities =
                SelectedCapabilities::select(owner.offered_capabilities(), capabilities)
                    .ok_or(label)?;
            assert_eq!(
                session.continuity.selected_capabilities.as_slice(),
                capabilities,
                "{label}"
            );
            let command_id = session.continuity.next_command_id;
            let reply = exchange(&owner, &mut session, command_id, kind, payload).await?;
            assert_eq!(reply, (CommandStatus::Rejected, Vec::new()), "{label}");
            assert_eq!(
                session.continuity.next_command_id,
                command_id + 1,
                "{label}"
            );
        }
        assert_eq!(bank_seed::financial_snapshot(&h).await?, before);
        let war_counts: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_guild_wars), (SELECT count(*) FROM game_guild_war_commands)",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(war_counts, (0, 0));
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
