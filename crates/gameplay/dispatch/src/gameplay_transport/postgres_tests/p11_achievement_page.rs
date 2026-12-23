//! A newly admitted controller's first achievements page can overlap a durability pass.
use super::death_ml_loss_composed_fixtures::current_fence;
use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::{Dependencies, TestResult};
use crate::achievement_catalogue::AccountAchievementsRequest;
use crate::durability::DurabilityRoot;
use crate::durability::account_achievement::{
    AchievementGrantOutcome, AchievementGrantRequest, AchievementSourceEvent,
};
use crate::foundation::{AuthenticatedTransportRefV1, CharacterId, GameSessionId};
use crate::gameplay_transport::connection::{
    AccountAchievementsReply, ConnectionIdentifiers, FirstEntryOutcome, FreshAdmissionAuthority,
    LogoutReply, admit_frame,
};
use oteryn_protocol_oteryn::account_achievements::{
    AchievementCompletion, decode_account_achievements_result,
};
use oteryn_protocol_oteryn::{ClientBootstrapValue, encode_client_bootstrap, logout::LogoutResult};
use std::future::{Future, poll_fn};
use std::task::Poll;

#[test]
fn p11_achievement_page_after_relog_waits_for_holder_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(scenario)
}

async fn scenario(admin: String) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "p11_achievement_page", true, false).await?;
    let recovery = RecoverySource::start(&h).await?;
    prepare_owned_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let mut owner = deps.owner(&h, &authority);
    owner.evidence = &recovery.evidence;
    // Logout saves the actor's monk values, which the relog checks against the stored vocation.
    super::saved_cast_state_fixtures::initialize_saved_cast_state(&deps, &owner).await?;
    owner
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;

    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = current_fence(&owner, admitted.game_session_id).await?;
    admitted.item_fence = Some(fence.item_fence());
    // The logout PvP refresh requires the lease that a normal first entry binds.
    deps.bind_lease(fence.item_fence()).await?;
    let key = "oteryn:achievement/here_fishy_fishy";
    let grants = h
        .root
        .commit_test_achievement_grants(
            owner.character,
            &h.node,
            fence,
            vec![AchievementGrantRequest {
                catalogue: owner.achievements.lookup(key),
                achievement_key: key.into(),
                source: AchievementSourceEvent {
                    kind: "oteryn:p11-achievement-relog".into(),
                    event_id: id(93).to_vec(),
                },
            }],
        )
        .await
        .map_err(debug)?;
    let [AchievementGrantOutcome::Granted(grant)] = grants.as_slice() else {
        return Err("fixture achievement grant was refused".into());
    };
    assert_eq!(grant.achievement_key, key);
    assert_eq!(
        owner.logout_session(admitted).await,
        LogoutReply::Result(LogoutResult::Accepted),
    );
    drop(owner);

    let next_deps = Dependencies::new()?;
    let mut owner = next_deps.owner(&h, &authority);
    owner.evidence = &recovery.evidence;
    let token = RecoverySource::fresh_token(91)?;
    let frame = encode_client_bootstrap(&ClientBootstrapValue {
        schema_revision: 1,
        character_id: CharacterId::decode(
            admitted
                .item_fence
                .ok_or("old item fence")?
                .character_id
                .as_bytes(),
        )
        .map_err(debug)?,
        admission_material: token.as_bytes(),
        client_build_id: "p11-achievements",
        supported_capabilities: &[],
    })
    .map_err(debug)?;
    let (mut server, _client) = tokio::io::duplex(1 << 20);
    let fresh = admit_frame(&mut server, &frame, &owner, &RelogIdentifiers)
        .await
        .map_err(debug)?;
    assert_ne!(fresh.game_session_id, admitted.game_session_id);
    assert!(matches!(
        fresh.first_entry,
        FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
    ));
    assert_eq!(fresh.continuity.next_command_id, 1);
    let controller = fresh.controller.ok_or("fresh controller")?;
    assert_eq!(controller.account_id, id(40));

    let payload = {
        // The admission's last pass may still be returning the single holder, so wait for it.
        let held = h.root.issue_ready_semantic_pass().await?;
        let query = owner.account_achievements(AccountAchievementsRequest {
            account_id: controller.account_id,
            page: 0,
            completion: AchievementCompletion::Completed,
            game_session_id: *fresh.game_session_id.as_bytes(),
            command_id: fresh.continuity.next_command_id,
        });
        let query = DurabilityRoot::with_holder_owner(query);
        let mut query = std::pin::pin!(query);
        let first = poll_fn(|cx| Poll::Ready(query.as_mut().poll(cx))).await;
        assert!(
            first.is_pending(),
            "busy holder refused the first page after relog: {first:?}"
        );
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        let reply = query.await;
        let AccountAchievementsReply::Page(payload) = reply else {
            return Err(format!("first page after relog returned {reply:?}").into());
        };
        payload
    };
    let page = decode_account_achievements_result(&payload).map_err(debug)?;
    assert_eq!(page.page, 0);
    assert_eq!(page.fact_count, 1);
    let [row] = page.rows.as_slice() else {
        return Err(format!("expected one persisted achievement, got {page:?}").into());
    };
    assert_eq!(row.key, key);
    assert_eq!(row.earned_at, grant.earned_at_unix_ms);

    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

struct RelogIdentifiers;
impl ConnectionIdentifiers for RelogIdentifiers {
    fn game_session_id(&self) -> Option<GameSessionId> {
        GameSessionId::decode(&id(91)).ok()
    }
    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
        AuthenticatedTransportRefV1::decode(&[91; 16]).ok()
    }
}
