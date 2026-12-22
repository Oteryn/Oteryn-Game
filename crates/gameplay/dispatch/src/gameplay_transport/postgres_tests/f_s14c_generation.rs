//! Replace the leader's controller using the real reconnect admission.
use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
use crate::bestiary_postgres_harness::{
    self as fixture, CHANNEL, Harness, TestResult, WORLD, debug, id,
};
use crate::foundation::{ChannelId, ChannelRuntimeV1, WorldId};
use crate::gameplay_transport::{
    ComposedFreshAdmission, canonical_uuid,
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    composed_test_owner::ComposedTestOwner,
    connection::{
        AdmittedSession, ControlLossResult, ControllerBinding, FirstEntryOutcome,
        FreshAdmissionAuthority, SessionContinuity,
    },
    item_fence_of,
    last_position::AdmissionPosition,
    team_finder_members::SessionTeamFinderView,
    world_required_capabilities::{BoundRequiredCapabilities, offered_for_scope},
};
use crate::world_party_runtime_postgres_cases::{
    FreshPlayerOwners, committed_fresh_player_from_source_owned,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::{Signer, SigningKey};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_protocol_oteryn::{
    team_finder::{LeaderListing, TeamTarget},
    team_finder_members::{
        self as wire, LeaderAction, MemberAction, MemberStatus, TeamFinderQuery, TeamFinderResult,
    },
};
use std::time::Duration;
use tokio::sync::Mutex;

const LISTING: LeaderListing = LeaderListing {
    min_level: 8,
    max_level: 120,
    vocation_mask: 15,
    slots: 1,
    free_slots: 1,
    party_members_join: false,
    timestamp: 1_700_000_000,
    target: TeamTarget::Boss(1234),
};
const ACTION: u32 = wire::COMMAND_TYPE_TEAM_FINDER_LEADER_ACTION;

#[test]
fn successor_replays_the_receipt_and_fences_the_stale_leader_decision() -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime().map_err(debug)?.block_on(async move {
                super::reset();
                let h = Harness::create(admin, "s14c_generation", false)
                    .await
                    .map_err(debug)?;
                let result = scenario(&h).await.map_err(debug);
                h.cleanup().await.map_err(debug)?;
                result
            })
        })?
        .join()
        .map_err(|_| "S14c reconnect thread panicked")??;
    eprintln!(
        "POSTGRES_CASE_COMPLETED successor_replays_the_receipt_and_fences_the_stale_leader_decision"
    );
    Ok(())
}

async fn scenario(h: &Harness) -> TestResult {
    let source = RecoverySource::start_on(&h.root, &h.node, None).await?;
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let players = FreshPlayerOwners {
        root: h.root.clone(),
        node: h.node.clone(),
        recovery: &h.recovery,
    };
    let (leader, _) =
        committed_fresh_player_from_source_owned(&players, 60, 63, 70, now, Some("platform-test"))
            .await?;
    let (applicant, _) =
        committed_fresh_player_from_source_owned(&players, 61, 64, 71, now, Some("platform-test"))
            .await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let channel = ChannelId::decode(&id(CHANNEL)).map_err(debug)?;
    let room = crate::content::qualify_native_entry_room(world).map_err(debug)?;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        h.node.fact().node_id(),
        h.node.fact().registration_revision(),
        1,
        1,
        "runtime-scope-assignment:1",
        5,
        ChannelContentPin::test(world),
    )
    .map_err(debug)?;
    let selected =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[6, 7, 21, 42, 200, 232])
            .ok_or("Team Finder selection")?;
    assert!(selected.contains(wire::CAPABILITY_TEAM_FINDER_MEMBERS_V1));
    let mut peers = Vec::new();
    for (current, account) in [(leader, 63), (applicant, 64)] {
        let session = current.current_game_session_id();
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        let mut continuity = SessionContinuity::FRESH;
        continuity.selected_capabilities = selected;
        peers.push(AdmittedSession {
            game_session_id: session,
            world_id: world,
            channel_id: channel,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::Positioned,
            controller: Some(ControllerBinding {
                transport: current.current_transport().ok_or("initial controller")?,
                account_id: id(account),
            }),
            continuity,
            item_fence: item_fence_of(current),
        });
    }
    let scope = leader.current_runtime_scope();
    let content = crate::world_runtime::ReferenceContentGeneration::from_content(room.door())
        .map_err(debug)?;
    let door_fence = crate::world_runtime::ScopeContentGenerationFence::for_test(
        scope,
        leader.current_scope_generation(),
        content,
    );
    let door = Mutex::new(
        crate::world_runtime::bind_native_entry_door(
            room.door(),
            &door_fence,
            scope,
            leader.current_scope_generation(),
        )
        .map_err(debug)?,
    );
    let spells = crate::spell::cast::v1_spell_book().map_err(debug)?;
    let achievements =
        crate::achievement_catalogue::AchievementCatalogue::embedded().map_err(debug)?;
    let charms =
        crate::content::charm_source::CanonicalCharmCatalogue::embedded().map_err(debug)?;
    let runtime = Mutex::new(runtime);
    let (content, _pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let premium = super::team_finder_premium_fixtures::coordinator(&h.root, id(63), &[id(64)]);
    let mut owner = ComposedTestOwner {
        root: &h.root,
        character: &authority,
        holder: &h.node,
        evidence: &source.evidence,
        world_id: world,
        channel_id: channel,
        required_capabilities: BoundRequiredCapabilities::for_channel_boot(
            &[],
            scope,
            1,
            &h.readiness_world_policy_revision().await?,
            offered_for_scope(false, None),
        )
        .map_err(debug)?,
        runtime: &runtime,
        door: &door,
        spells: &spells,
        achievements: &achievements,
        imported_charms: &charms,
        room: &room,
    }
    .build();
    owner.active_generation = Some(content.active().ok_or("active content generation")?);
    owner.premium_coordinator = Some(&premium);
    for (peer, account) in peers.iter_mut().zip([63, 64]) {
        owner.admit_premium(id(account), peer.game_session_id);
        assert!(
            owner
                .session_premium_gate(peer.game_session_id)
                .await
                .premium_current()
        );
        owner.admit_progression_session(peer).await;
        owner.admit_loop_training(peer).await;
        let fence = owner
            .current_quest_fence(peer.game_session_id)
            .await
            .map_err(debug)?
            .ok_or("current gameplay fence")?;
        assert!(owner.track_restored(
            peer.game_session_id,
            peer.runtime_actor.ok_or("current actor")?,
            &AdmissionPosition::FirstLogin,
            fence
        ));
    }
    let [old, applicant]: [AdmittedSession; 2] =
        peers.try_into().map_err(|_| "two admitted peers")?;
    exercise(h, &owner, old, applicant).await
}

async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut old: AdmittedSession,
    applicant: AdmittedSession,
) -> TestResult {
    let mut old_view = SessionTeamFinderView::default();
    let mut applicant_view = SessionTeamFinderView::default();
    assert_eq!(
        owner.team_finder_leader(old, 900, Some(LISTING)).await,
        Some(true)
    );
    request(owner, applicant, &mut applicant_view, 1, 2).await?;
    let applicants = TeamFinderQuery::Applicants { after: None };
    let projection = query(owner, old, &mut old_view, 901, applicants).await?;
    let TeamFinderResult::Applicants { members, .. } = &projection else {
        return Err("expected pending applicant".into());
    };
    assert_eq!(members.len(), 2);
    assert_eq!(members[1].status, MemberStatus::Pending);
    let member = members[1].handle;
    let invite = wire::encode_leader_action(LeaderAction::Invite { member }).map_err(debug)?;
    let query_id = old.continuity.next_command_id;
    let decision_id = query_id.checked_add(1).ok_or("leader command ordinal")?;
    let payload = wire::encode_query(applicants).map_err(debug)?;
    // Let the real command stream retain the predecessor's continuity for
    // reconnect. The peer discards the invitation acknowledgement.
    super::admitted_wire_fixtures::drive(owner, &mut old, async |peer| {
        let reply = peer
            .send(query_id, wire::COMMAND_TYPE_TEAM_FINDER_QUERY, &payload)
            .await?;
        assert_eq!(wire::decode_result(&reply).map_err(debug)?, projection);
        drop(peer.send(decision_id, ACTION, &invite).await?);
        Ok(())
    })
    .await?;
    assert_state(h, Some(2), 2).await?;

    assert_eq!(
        owner.lose_control(old, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    let token = reconnect_token(h, old).await?;
    let successor = resume_same_session(
        owner,
        old.game_session_id,
        &token,
        79,
        old.continuity.selected_capabilities.as_slice(),
    )
    .await?;
    assert_eq!(successor.game_session_id, old.game_session_id);
    assert_eq!(
        successor.continuity.connection_generation,
        old.continuity.connection_generation + 1
    );
    assert!(owner.reconnect_controller_current(successor).await);
    assert!(!owner.reconnect_controller_current(old).await);
    assert_eq!(h.count("game_team_finder_active_listings").await?, 0);
    assert_state(h, None, 2).await?;

    let mut successor_view = SessionTeamFinderView::default();
    assert_eq!(
        owner
            .team_finder_members_command(
                successor,
                decision_id,
                ACTION,
                &invite,
                &mut successor_view
            )
            .await,
        Some((true, Vec::new()))
    );
    assert_state(h, None, 2).await?;
    assert_eq!(
        owner.team_finder_leader(successor, 4, Some(LISTING)).await,
        Some(true)
    );
    request(owner, applicant, &mut applicant_view, 3, 4).await?;
    assert_state(h, Some(1), 3).await?;
    let deny = wire::encode_leader_action(LeaderAction::Deny { member }).map_err(debug)?;
    assert_eq!(
        owner
            .team_finder_members_command(old, 5, ACTION, &deny, &mut old_view)
            .await,
        None
    );
    assert_state(h, Some(1), 3).await?;
    Ok(())
}

async fn assert_state(h: &Harness, status: Option<i16>, receipts: i64) -> TestResult {
    let actual: Option<i16> = sqlx::query_scalar("SELECT status FROM game_team_finder_members")
        .fetch_optional(&h.pool)
        .await?;
    assert_eq!(actual, status);
    assert_eq!(
        h.count("game_team_finder_members").await?,
        i64::from(status.is_some())
    );
    assert_eq!(h.count("game_team_finder_member_receipts").await?, receipts);
    assert_eq!(h.count("game_party_invitations").await?, 0);
    assert_eq!(h.count("game_party_members").await?, 0);
    Ok(())
}

async fn request(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    applicant: AdmittedSession,
    view: &mut SessionTeamFinderView,
    query_id: u64,
    action_id: u64,
) -> TestResult {
    let TeamFinderResult::Browse { listings, next } = query(
        owner,
        applicant,
        view,
        query_id,
        TeamFinderQuery::Browse { after: None },
    )
    .await?
    else {
        return Err("expected one listing".into());
    };
    assert_eq!(next, None);
    assert_eq!(listings.len(), 1);
    assert_eq!(listings[0].status, MemberStatus::None);
    let payload = wire::encode_member_action(MemberAction::Request {
        leader: listings[0].leader_handle,
    })
    .map_err(debug)?;
    assert_eq!(
        owner
            .team_finder_members_command(
                applicant,
                action_id,
                wire::COMMAND_TYPE_TEAM_FINDER_MEMBER_ACTION,
                &payload,
                view
            )
            .await,
        Some((true, Vec::new()))
    );
    Ok(())
}

async fn query(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    peer: AdmittedSession,
    view: &mut SessionTeamFinderView,
    id: u64,
    query: TeamFinderQuery,
) -> TestResult<TeamFinderResult> {
    let payload = wire::encode_query(query).map_err(debug)?;
    let (accepted, reply) = owner
        .team_finder_members_command(
            peer,
            id,
            wire::COMMAND_TYPE_TEAM_FINDER_QUERY,
            &payload,
            view,
        )
        .await
        .ok_or("Team Finder query unsettled")?;
    assert!(accepted);
    Ok(wire::decode_result(&reply).map_err(debug)?)
}

async fn reconnect_token(h: &Harness, old: AdmittedSession) -> TestResult<String> {
    // The shared producer's standard grant is scoped to its House fixture.
    // Re-sign that fixture's shape for the actual leader and channel policy.
    let fixture_grant = RecoverySource::token(79)?;
    let mut parts = fixture_grant.split('.');
    let header = parts.next().ok_or("recovery header")?;
    let encoded = parts.next().ok_or("recovery claims")?;
    let mut claims: serde_json::Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(encoded)?)?;
    claims["account_id"] =
        canonical_uuid(&old.controller.ok_or("leader controller")?.account_id).into();
    claims["character_id"] = canonical_uuid(
        old.item_fence
            .ok_or("leader durability fence")?
            .character_id
            .as_bytes(),
    )
    .into();
    claims["world_policy_revision"] = h.readiness_world_policy_revision().await?.into();
    let unsigned = format!(
        "{header}.{}",
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims)?)
    );
    let signature = SigningKey::from_bytes(&[23; 32]).sign(unsigned.as_bytes());
    Ok(format!(
        "{unsigned}.{}",
        URL_SAFE_NO_PAD.encode(signature.to_bytes())
    ))
}
