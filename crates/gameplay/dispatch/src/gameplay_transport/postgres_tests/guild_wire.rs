//! GUILD-WIRE-1: real admitted connection bytes and native Guild persistence.
use super::guild_wire_fixtures::{exchange};

#[path = "guild_wire/paging.rs"]
mod paging;

use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::domain::CharacterId;
use crate::durability::guild_chat_fixture as seed;

use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority,
};

use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use oteryn_protocol_oteryn::guild::*;
use oteryn_protocol_oteryn::CommandStatus;

#[test]
fn guild_wire_postgres_real_dispatch() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario().map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "guild wire e2e panicked")??;
    Ok(())
}

async fn intent(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    action: GuildIntent,
    code: u8,
) -> TestResult<GuildIntentResult> {
    let id = admitted.continuity.next_command_id;
    let (status, bytes) = exchange(
        owner,
        admitted,
        id,
        COMMAND_TYPE_GUILD_INTENT,
        &encode_guild_intent(&action).map_err(debug)?,
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    let r = decode_guild_intent_result(&bytes).map_err(debug)?;
    assert_eq!(r.code, code);
    Ok(r)
}
async fn query(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    q: GuildQuery,
) -> TestResult<GuildQueryResult> {
    let id = admitted.continuity.next_command_id;
    let (status, bytes) = exchange(
        owner,
        admitted,
        id,
        COMMAND_TYPE_GUILD_QUERY,
        &encode_guild_query(&q).map_err(debug)?,
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    decode_guild_query_result(&bytes).map_err(debug)
}
fn scenario() -> TestResult {
    run(|admin| async move {
        reset();
        let h =
            Harness::create_with_admission_seed(admin, "guild_wire_dispatch", true, false).await?;
        prepare_current_session(&h).await?;
        seed::prepare(&h.pool).await?;
        sqlx::raw_sql(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../apps/game-server/migrations/0161_guild_roster_keyset.sql"
        )))
        .execute(&h.pool)
        .await?;
        let base = super::fixture::fence(1)?;
        let base = crate::durability::item_transfer::CurrentCharacterItemFence {
            character_id: base.character_id,
            game_session_id: base.game_session_id,
            connection_generation: base.connection_generation,
            character_lease_generation: 1,
            runtime_scope: base.runtime_scope,
            scope_ownership_generation: base.scope_ownership_generation,
        };
        let mut guest_fences = Vec::new();
        for (n, name) in [(90, "Guest One"), (91, "Guest Two")] {
            seed::historical_character(
                &h.pool,
                n,
                CharacterId::from_bytes(seed::sid(n, 1)).map_err(debug)?,
                seed::sid(n, 2),
                id(42),
                name,
            )
            .await?;
            guest_fences.push(seed::historical_session(&h.pool, n, base).await?);
        }
        seed::guard(&h.pool).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        // This scenario has three simultaneous native sessions; the shared fixture defaults to two.
        let mut runtime = crate::foundation::ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            3,
            crate::foundation::ChannelContentPin::test(deps.admitted.world_id),
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        deps.admitted.runtime_actor = Some(deps.actor);
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let coordinator =
            crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
                Default::default(),
                None,
                None,
                Some(h.root.clone()),
            );
        let mut owner = deps.owner(&h, &authority);
        owner.premium_coordinator = Some(&coordinator);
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
        leader.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[40])
                .ok_or("guild selection")?;
        let initial_leader = leader;
        let mut guests = Vec::new();
        for fence in guest_fences {
            let actor = {
                let mut runtime = owner.runtime.lock().await;
                let reservation = runtime
                    .reserve_fresh_session(fence.game_session_id)
                    .map_err(debug)?;
                let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
                runtime
                    .initialize_first_entry_position(actor)
                    .map_err(debug)?;
                actor
            };
            deps.initialize_player(&owner, actor, fence.game_session_id)
                .await;
            guests.push(AdmittedSession {
                game_session_id: fence.game_session_id,
                runtime_actor: Some(actor),
                item_fence: Some(fence),
                controller: None,
                ..leader
            });
        }
        let mut one = guests[0];
        let mut two = guests[1];
        let character = *one.item_fence.ok_or("guest fence")?.character_id.as_bytes();
        let second = *two.item_fence.ok_or("guest fence")?.character_id.as_bytes();
        // Prove the Guild mutation fence on a fresh command, before reconnect's independent
        // Bank reconciliation prelude can reject the same stale lease first.
        let mut stale = leader;
        stale
            .item_fence
            .as_mut()
            .ok_or("fence")?
            .character_lease_generation += 1;
        let stale_command = stale.continuity.next_command_id;
        assert_eq!(
            exchange(
                &owner,
                &mut stale,
                stale_command,
                COMMAND_TYPE_GUILD_INTENT,
                &encode_guild_intent(&GuildIntent::Found {
                    name: "Wire Guild".into()
                })
                .map_err(debug)?
            )
            .await?
            .0,
            CommandStatus::Rejected
        );
        // Even a rejected command advances this GameSession's ingress. Retain its ended
        // continuity while restoring the current lease for the next fresh command.
        leader.continuity = stale.continuity;
        let found_command = leader.continuity.next_command_id;
        let found = encode_guild_intent(&GuildIntent::Found {
            name: "Wire Guild".into(),
        })
        .map_err(debug)?;
        let (status, receipt) = super::guild_wire_fixtures::exchange_with_holder_pressure(
            &owner,
            &mut leader,
            found_command,
            COMMAND_TYPE_GUILD_INTENT,
            &found,
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        let r = decode_guild_intent_result(&receipt).map_err(debug)?;
        assert_eq!(r.code, 1);
        let guild = r.guild;
        assert_eq!(r.revision, Some(1));
        // Reconnect before acknowledgement replaces only the connection: the ended
        // high-water mark and server sequence survive, and the reserved ID replays.
        let (status, replayed) = exchange(
            &owner,
            &mut leader,
            found_command,
            COMMAND_TYPE_GUILD_INTENT,
            &found,
        )
        .await?;
        assert_eq!(status, CommandStatus::DuplicateReplay);
        assert_eq!(replayed, receipt);
        assert_eq!(decode_guild_intent_result(&replayed).map_err(debug)?, r);
        let changed = encode_guild_intent(&GuildIntent::Found {
            name: "Other Guild".into(),
        })
        .map_err(debug)?;
        let (status, replayed) = exchange(
            &owner,
            &mut leader,
            found_command,
            COMMAND_TYPE_GUILD_INTENT,
            &changed,
        )
        .await?;
        // FND-02 §13.4: replacement bytes are not interpreted as a new Guild intent.
        assert_eq!(status, CommandStatus::DuplicateReplay);
        assert_eq!(replayed, receipt);
        assert_eq!(decode_guild_intent_result(&replayed).map_err(debug)?, r);
        intent(&owner, &mut leader, GuildIntent::Leave { guild }, 2).await?; // leader cannot leave
        intent(&owner, &mut one, GuildIntent::Join { guild }, 5).await?; // not invited
        let invite = GuildIntent::Invite {
            guild,
            name: "Guest One".into(),
        };
        let bytes = encode_guild_intent(&invite).map_err(debug)?;
        let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
        let attempt = owner.guild_wire(
            leader,
            leader.continuity.next_command_id,
            COMMAND_TYPE_GUILD_INTENT,
            &bytes,
        );
        assert!(
            crate::gameplay_transport::detect_parked_command(attempt).await.is_err(),
            "an invite waiting for its name lookup must park",
        );
        assert!(owner.runtime.try_lock().is_ok());
        drop(held);
        intent(&owner, &mut leader, invite, 1).await?;
        let invitations = query(&owner, &mut one, GuildQuery::Invitations).await?;
        assert!(
            matches!(invitations,GuildQueryResult::Invitations(ref list) if list.len()==1 && list[0].guild==guild)
        );
        intent(&owner, &mut one, GuildIntent::Join { guild }, 1).await?;
        assert_eq!(
            query(&owner, &mut one, GuildQuery::Invitations).await?,
            GuildQueryResult::Invitations(vec![])
        );
        let GuildQueryResult::Own(Some(summary)) =
            query(&owner, &mut leader, GuildQuery::Own).await?
        else {
            return Err("missing own guild".into());
        };
        {
            let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
            let payload = encode_guild_query(&GuildQuery::Own).map_err(debug)?;
            let mut replay = Box::pin(crate::durability::DurabilityRoot::with_holder_owner(
                owner.guild_wire(leader, leader.continuity.next_command_id, COMMAND_TYPE_GUILD_QUERY, &payload),
            ));
            let pending = std::future::poll_fn(|cx| {
                std::task::Poll::Ready(std::future::Future::poll(replay.as_mut(), cx).is_pending())
            }).await;
            assert!(pending, "Guild query must queue behind a busy holder");
            assert!(owner.runtime.try_lock().is_ok(), "Guild query must release runtime custody while queued");
            drop(held);
            let crate::gameplay_transport::guild_intent::GuildReply::Payload(reply) = replay.await else {
                return Err("Guild query did not recover when the holder returned".into());
            };
            assert_eq!(decode_guild_query_result(&reply).map_err(debug)?, GuildQueryResult::Own(Some(summary.clone())));
        }
        assert_eq!(summary.name, "Wire Guild");
        assert_eq!(summary.own_rank, 1);
        assert_eq!(summary.ranks, vec!["Leader", "Vice Leader", "Member"]);
        intent(
            &owner,
            &mut leader,
            GuildIntent::SetRank {
                guild,
                character,
                level: 2,
                expected_revision: summary.revision - 1,
            },
            13,
        )
        .await?;
        intent(
            &owner,
            &mut leader,
            GuildIntent::SetRank {
                guild,
                character,
                level: 2,
                expected_revision: summary.revision,
            },
            1,
        )
        .await?;
        intent(
            &owner,
            &mut one,
            GuildIntent::Kick {
                guild,
                character: *leader.item_fence.ok_or("leader")?.character_id.as_bytes(),
            },
            2,
        )
        .await?;
        intent(
            &owner,
            &mut leader,
            GuildIntent::Invite {
                guild,
                name: "Guest Two".into(),
            },
            1,
        )
        .await?;
        intent(
            &owner,
            &mut leader,
            GuildIntent::RevokeInvite {
                guild,
                character: second,
            },
            1,
        )
        .await?;
        intent(&owner, &mut two, GuildIntent::Join { guild }, 5).await?;
        intent(
            &owner,
            &mut leader,
            GuildIntent::Invite {
                guild,
                name: "Guest Two".into(),
            },
            1,
        )
        .await?;
        let revoke = |name: &str| GuildIntent::RevokeInviteByName {
            guild,
            name: name.into(),
        };
        let command = leader.continuity.next_command_id;
        let (status, _) = exchange(
            &owner,
            &mut leader,
            command,
            COMMAND_TYPE_GUILD_INTENT,
            &encode_guild_intent(&revoke("Guest Two")).map_err(debug)?,
        )
        .await?;
        assert_eq!(
            status,
            CommandStatus::Rejected,
            "revoking by name needs capability 801"
        );
        let without_names = leader.continuity.selected_capabilities;
        leader.continuity.selected_capabilities = SelectedCapabilities::select(
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[6, 7, 36, 40, 656, CAPABILITY_GUILD_BY_NAME_V1],
        )
        .ok_or("guild by-name selection")?;
        intent(&owner, &mut leader, revoke("Nobody Known"), 5).await?;
        intent(&owner, &mut leader, revoke("guest two"), 1).await?;
        intent(&owner, &mut leader, revoke("Guest Two"), 5).await?;
        intent(&owner, &mut two, GuildIntent::Join { guild }, 5).await?;
        leader.continuity.selected_capabilities = without_names;
        intent(
            &owner,
            &mut leader,
            GuildIntent::Invite {
                guild,
                name: "Guest Two".into(),
            },
            1,
        )
        .await?;
        intent(&owner, &mut two, GuildIntent::Join { guild }, 1).await?;
        intent(
            &owner,
            &mut leader,
            GuildIntent::Kick {
                guild,
                character: second,
            },
            1,
        )
        .await?;
        assert_eq!(
            query(&owner, &mut two, GuildQuery::Own).await?,
            GuildQueryResult::Own(None)
        );
        let GuildQueryResult::Roster { members, next, .. } =
            query(&owner, &mut one, GuildQuery::Roster { guild, after: None }).await?
        else {
            return Err("missing roster".into());
        };
        assert_eq!(members.len(), 2);
        assert_eq!(members[1].character, character);
        assert_eq!(members[1].level, 2);
        assert!(next.is_none());
        intent(&owner, &mut one, GuildIntent::Leave { guild }, 1).await?;
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_guild_members WHERE guild_id=encode($1,'hex')::uuid",
        )
        .bind(guild.as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(count, 1);
        let revision:String=sqlx::query_scalar("SELECT character_revision::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(revision, "1");
        let mut old = leader;
        old.continuity.selected_capabilities = SelectedCapabilities::NONE;
        let command = old.continuity.next_command_id;
        assert_eq!(
            exchange(
                &owner,
                &mut old,
                command,
                COMMAND_TYPE_GUILD_QUERY,
                &encode_guild_query(&GuildQuery::Own).map_err(debug)?
            )
            .await?
            .0,
            CommandStatus::Rejected
        );
        let command = old.continuity.next_command_id;
        assert_eq!(
            exchange(
                &owner,
                &mut old,
                command,
                COMMAND_TYPE_GUILD_INTENT,
                &encode_guild_intent(&GuildIntent::Found {
                    name: "No Capability".into()
                })
                .map_err(debug)?
            )
            .await?
            .0,
            CommandStatus::Rejected
        );
        // Capability-negative replacements also consume fresh IDs on the same session.
        let selected = leader.continuity.selected_capabilities;
        leader.continuity = old.continuity;
        leader.continuity.selected_capabilities = selected;
        let command = leader.continuity.next_command_id;
        assert_eq!(
            exchange(
                &owner,
                &mut leader,
                command,
                COMMAND_TYPE_GUILD_INTENT,
                &[0xff]
            )
            .await?
            .0,
            CommandStatus::Rejected
        );
        // No in-memory Guild cache: new composed owner and reopened authority read committed data.
        drop(owner);
        drop(authority);
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut restarted = deps.owner(&h, &authority);
        restarted.premium_coordinator = Some(&coordinator);
        deps.initialize(&restarted).await;
        // deps.owner builds a fresh ChannelSessionStates/SessionCommands directory. These
        // synthetic connections start at its initial continuity to exercise the durable
        // Guild journal, not to claim production same-GameSession recovery after truth loss.
        let mut reloaded = initial_leader;
        let GuildQueryResult::Own(Some(summary)) =
            query(&restarted, &mut reloaded, GuildQuery::Own).await?
        else {
            return Err("guild lost on reload".into());
        };
        assert_eq!(summary.name, "Wire Guild");
        assert_eq!(summary.revision, 12);
        assert_eq!(reloaded.continuity.next_command_id, found_command);
        // Here ingress has no retained founding result, so the changed input reaches the
        // native Guild receipt conflict check under the original durable command identity.
        let (status, bytes) = exchange(
            &restarted,
            &mut reloaded,
            found_command,
            COMMAND_TYPE_GUILD_INTENT,
            &changed,
        )
        .await?;
        assert_eq!(status, CommandStatus::Rejected);
        assert!(bytes.is_empty());
        drop(restarted);
        // A second fresh directory avoids replaying the conflict rejection retained above.
        // Reserve the preceding ID with a read, then replay the original durable receipt.
        let mut restarted = deps.owner(&h, &authority);
        restarted.premium_coordinator = Some(&coordinator);
        deps.initialize(&restarted).await;
        let mut replay = initial_leader;
        assert_eq!(
            query(&restarted, &mut replay, GuildQuery::Own).await?,
            GuildQueryResult::Own(Some(summary))
        );
        assert_eq!(replay.continuity.next_command_id, found_command);
        let (status, replayed) = exchange(
            &restarted,
            &mut replay,
            found_command,
            COMMAND_TYPE_GUILD_INTENT,
            &found,
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(replayed, receipt);
        assert_eq!(decode_guild_intent_result(&replayed).map_err(debug)?, r);
        let rows: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_guild_operations WHERE result=0")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(rows, 12);
        let events: i64 = sqlx::query_scalar("SELECT count(*) FROM game_guild_event_outbox")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(events, 12);
        drop(restarted);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
