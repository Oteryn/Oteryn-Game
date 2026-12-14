use super::party_membership_fixtures::{HuntCase, run_hunt};
use oteryn_protocol_oteryn::analyser_party::ValuationSource;

#[test]
fn analyser_party_reset_through_route_clears_shared_measurements() -> super::TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_hunt(admin, HuntCase::Reset)
}

#[test]
fn analyser_party_reset_recovery_keeps_member_loot() -> super::TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_hunt(admin, HuntCase::ResetRecovery)
}

#[test]
fn analyser_party_member_reads_committed_reset_before_leader_reply() -> super::TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_hunt(admin, HuntCase::ResetPendingRead)
}

#[test]
fn analyser_party_member_totals_and_valuation_survive_leader_grace_expiry() -> super::TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_hunt(admin, HuntCase::ResetLeaderExpiry)
}

#[test]
fn analyser_party_valuation_through_route_reprices_retained_counts() -> super::TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_hunt(admin, HuntCase::Valuation)
}

#[test]
fn analyser_npc_mean_buy_price_through_route() -> super::TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_hunt(admin, HuntCase::NpcPrices)
}

#[test]
fn analyser_party_write_distinguishes_leadership_and_invalid_valuation() -> super::TestResult {
    analyser_party_write(None, false)
}

#[test]
fn analyser_party_mutations_rollback_when_reply_projection_fails() -> super::TestResult {
    analyser_party_write(Some(false), false)
}

#[test]
fn analyser_party_mutations_reconcile_lost_commit_ack() -> super::TestResult {
    analyser_party_write(Some(true), false)
}

#[test]
fn analyser_party_mutations_resume_after_inline_receipt_read_fails() -> super::TestResult {
    analyser_party_write(Some(true), true)
}

fn analyser_party_write(lose_ack: Option<bool>, resume: bool) -> super::TestResult {
    use super::admitted_wire_fixtures::drive;
    use super::cyclopedia_fixtures::support::exchange;
    use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
    use super::{
        Dependencies,
        fixture::{Harness, debug, id},
        prepare_current_session,
    };
    use crate::gameplay_transport::capabilities::{
        BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
    };
    use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
    use oteryn_protocol_oteryn::refusal_detail::{
        RefusalDetail as Reason, split_command_refusal_detail,
    };
    use oteryn_protocol_oteryn::{
        CommandStatus,
        analyser_party::{HuntInterval, HuntRequest, Price, ValuationSource},
    };

    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_async(move |admin| async move {
        let h =
            Harness::create_with_admission_seed(admin, "analyser_refusals", true, false).await?;
        prepare_current_session(&h).await?;
        h.seed_appearance_observer().await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (activation, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
        let room = crate::content::qualify_native_entry_room(world).map_err(debug)?;
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            room.map_revision_digest(),
            (0, 0, 0),
        );
        let deps = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut admitted = deps.admitted;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(admitted.game_session_id)
                .await?
                .0;
        {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    deps.actor,
                    admitted.game_session_id,
                    current.current_character_lease(),
                )
                .map_err(debug)?;
        }
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        admitted.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = activation.active();
        deps.initialize(&owner).await;
        let index = owner
            .active_generation
            .and_then(|generation| generation.native_gameplay())
            .and_then(|native| native.item_index())
            .ok_or("pinned item index")?;
        let known = index
            .definition_ref("Item", "oteryn:item.tibia.i3415", "definition-r1")
            .ok_or("fixture item")?
            .get();
        let valuation = |item| {
            HuntRequest::Valuation(
                ValuationSource::Leader,
                vec![Price {
                    item,
                    loot: Some(17),
                    supply: Some(3),
                }],
            )
        };
        assert!(index.definition_at(std::num::NonZeroU32::MAX).is_none());

        let party = id(90);
        let leader = id(101);
        let member = current.current_character_lease().character_id();
        let mut tx = h.pool.begin().await?;
        sqlx::query("INSERT INTO game_parties(party_id,world_id,leader_character_id,revision,next_seq) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,3)")
            .bind(party.as_slice()).bind(world.as_bytes().as_slice()).bind(leader.as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_party_members(character_id,party_id,seq,presence_state) VALUES(encode($1,'hex')::uuid,encode($3,'hex')::uuid,1,3),(encode($2,'hex')::uuid,encode($3,'hex')::uuid,2,3)")
            .bind(leader.as_slice()).bind(member.as_bytes().as_slice()).bind(party.as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        let mut details = Vec::new();
        let mut expected = Vec::new();
        for selected in [false, true] {
            let mut caps = vec![6, 10, 42, 66, 597, 598];
            if selected {
                caps.push(744);
            }
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &caps)
                    .ok_or("party analyser selection")?;
            sqlx::query("UPDATE game_parties SET leader_character_id=encode($1,'hex')::uuid, revision=revision+1")
                .bind(leader.as_slice()).execute(&h.pool).await?;
            for (request, reason) in [
                (HuntRequest::Reset, Reason::NotPartyLeader),
                (valuation(known), Reason::NotPartyLeader),
                (valuation(u32::MAX), Reason::NotPartyLeader),
                (valuation(u32::MAX), Reason::InvalidValuationItem),
            ] {
                if reason == Reason::InvalidValuationItem {
                    sqlx::query("UPDATE game_parties SET leader_character_id=encode($1,'hex')::uuid, revision=revision+1")
                        .bind(member.as_bytes().as_slice()).execute(&h.pool).await?;
                }
                let (kind, payload) = request.encode()?;
                let command = admitted.continuity.next_command_id;
                let (status, bytes) =
                    exchange(&owner, &mut admitted, command, kind, &payload).await?;
                assert_eq!(status, CommandStatus::Rejected);
                let (base, detail) = split_command_refusal_detail(&bytes).map_err(debug)?;
                assert!(base.is_empty());
                details.push(detail);
                expected.push(selected.then_some(reason));
            }
        }
        let (interval, market): (i64, bool) = sqlx::query_as(
            "SELECT hunt_interval, NOT hunt_uses_leader_prices AND hunt_leader_prices = '[]'::jsonb FROM game_parties",
        ).fetch_one(&h.pool).await?;
        assert_eq!((interval, market), (0, true));
        for request in [
            HuntRequest::Reset,
            valuation(known),
            HuntRequest::Valuation(ValuationSource::Market, vec![]),
        ] {
            use crate::gameplay_transport::party_command::{
                FULL_PARTY_HUNT_HANDLES, LOSE_PARTY_HUNT_COMMIT_ACK,
            };
            let (kind, payload) = request.encode()?;
            if lose_ack == Some(false) {
                let command = admitted.continuity.next_command_id;
                let reply = FULL_PARTY_HUNT_HANDLES.scope(
                    (), exchange(&owner, &mut admitted, command, kind, &payload)
                ).await?;
                assert_eq!(reply.0, CommandStatus::Rejected);
                let (interval, market): (i64, bool) = sqlx::query_as(
                    "SELECT hunt_interval, NOT hunt_uses_leader_prices AND hunt_leader_prices = '[]'::jsonb FROM game_parties",
                ).fetch_one(&h.pool).await?;
                assert_eq!((interval, market), (0, true));
                continue;
            }
            if resume {
                use crate::gameplay_transport::party_command::FAIL_PARTY_HUNT_INLINE_RECEIPT_READ;
                use super::daily_reward_fixtures::{results, serve_from};

                let id = admitted.continuity.next_command_id;
                let request = [(kind, payload.as_slice())];
                let (_, frames) = LOSE_PARTY_HUNT_COMMIT_ACK.scope(std::cell::Cell::new(true),
                    FAIL_PARTY_HUNT_INLINE_RECEIPT_READ.scope((),
                        serve_from(&owner, &mut admitted, id, &request),
                    ),
                ).await?;
                assert!(results(&frames)?.is_empty(), "no fabricated refusal");
                let retained: serde_json::Value = sqlx::query_scalar(
                    "SELECT result->'hunt_reply' FROM game_world_party_receipts WHERE command_id=$1::text::numeric",
                ).bind(id.to_string()).fetch_one(&h.pool).await?;
                assert!(!owner.states.command_ingress.resumable(&admitted));
                owner.recover_pending_use_receipt(&admitted).await.ok_or("party recovery")?;
                owner.states.command_ingress.recover_trade_continuity(&mut admitted)
                        .ok_or("recovered command counters")?;
                    assert!(owner.states.command_ingress.resumable(&admitted), "party ordinal settled");
                let (_, frames) = serve_from(&owner, &mut admitted, id, &request).await?;
                let replay = results(&frames)?;
                assert_eq!(
                    replay,
                    [(id, CommandStatus::DuplicateReplay, serde_json::from_value(retained)?)],
                );
                let interval: i64 = sqlx::query_scalar("SELECT hunt_interval FROM game_parties")
                    .fetch_one(&h.pool).await?;
                assert_eq!(interval, 1, "recovery did not execute a second reset");
                continue;
            }
            let send = drive(&owner, &mut admitted, async |peer| {
                let id = peer.next;
                let bytes = peer.send(id, kind, &payload).await?;
                assert_eq!(peer.send(id, kind, &payload).await?, bytes);
                let reply = HuntInterval::decode(&bytes)?;
                assert_eq!(reply.number, 1);
                assert_eq!(
                    reply.source,
                    if matches!(request, HuntRequest::Valuation(ValuationSource::Leader, _)) {
                        ValuationSource::Leader
                    } else {
                        ValuationSource::Market
                    }
                );
                Ok(())
            });
            if lose_ack == Some(true) {
                LOSE_PARTY_HUNT_COMMIT_ACK
                    .scope(std::cell::Cell::new(true), send)
                    .await?;
            } else {
                send.await?;
            }
            let interval: i64 = sqlx::query_scalar("SELECT hunt_interval FROM game_parties")
                .fetch_one(&h.pool).await?;
            assert_eq!(interval, 1);
        }
        assert_eq!(details, expected, "party write refusal details");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await.map_err(debug)?;
        Ok(())
    })
}

#[test]
fn analyser_party_inline_leader_valuation_recovery_keeps_late_joiner_loot() -> super::TestResult {
    run_inline_recovery(HuntCase::InlineRecovery(ValuationSource::Leader))
}

#[test]
fn analyser_party_inline_market_valuation_recovery_keeps_late_joiner_loot() -> super::TestResult {
    run_inline_recovery(HuntCase::InlineRecovery(ValuationSource::Market))
}

#[test]
fn analyser_party_inline_reset_recovery_installs_the_interval_before_reply() -> super::TestResult {
    run_inline_recovery(HuntCase::InlineResetRecovery)
}

#[test]
fn analyser_party_busy_valuation_keeps_loot_published_before_retry() -> super::TestResult {
    run_inline_recovery(HuntCase::BusyValuation)
}

#[test]
fn analyser_party_busy_settings_failure_leaves_reply_retryable() -> super::TestResult {
    run_inline_recovery(HuntCase::BusySettingsFailure)
}

#[test]
fn analyser_party_busy_reset_requires_promotion_before_reply() -> super::TestResult {
    run_inline_recovery(HuntCase::BusyReset)
}

fn run_inline_recovery(case: HuntCase) -> super::TestResult {
    let Some(admin) = crate::bestiary_postgres_harness::configured_admin() else {
        return Ok(());
    };
    run_hunt(admin, case)
}
