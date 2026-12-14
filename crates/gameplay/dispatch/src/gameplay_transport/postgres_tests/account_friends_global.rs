//! Account Friends through each world's admitted VIP command stream and the durable owner.
use super::cyclopedia_fixtures::support::exchange;
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, chat_world_fixture, prepare_current_session, reset};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{AdmittedSession, FirstEntryOutcome};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use oteryn_protocol_oteryn::{CommandStatus, chat, vip, vip_presence};
use serde_json::Value;
use vip::Operation::*;

#[test]
fn account_friends_postgres_cross_world_disclosure_and_invitation_block() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| run(scenario).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "cross-world Friends scenario panicked")??;
    Ok(())
}

async fn call(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: &mut AdmittedSession,
    operation: vip::Operation,
    number: u64,
    text: &str,
    groups: &[u8],
    code: u8,
) -> TestResult<Value> {
    let (kind, bytes) = vip::encode_request(&vip::Request {
        operation,
        number,
        text: text.into(),
        icon: 0,
        notify: false,
        groups: groups.to_vec(),
    })
    .map_err(debug)?;
    let command = session.continuity.next_command_id;
    let (status, reply) = exchange(owner, session, command, kind, &bytes).await?;
    assert_eq!(status, CommandStatus::Accepted);
    let reply = vip::decode_result(&reply).map_err(debug)?;
    assert_eq!(reply.code, code, "{operation:?}");
    Ok(if reply.view.is_empty() {
        Value::Null
    } else {
        serde_json::from_str(&reply.view)?
    })
}

async fn scenario(admin: String) -> TestResult {
    reset();
    let h =
        Harness::create_with_admission_seed(admin, "account_friends_global", true, false).await?;
    eprintln!(
        "POSTGRES_STARTED account_friends_postgres_cross_world_disclosure_and_invitation_block"
    );
    prepare_current_session(&h).await?;
    let (peer_node, peer_deps) = chat_world_fixture::admit_second_node_on_world(&h, id(84)).await?;
    let alternate = "Receiver Alternate";
    crate::durability::guild_chat_fixture::historical_character(
        &h.pool,
        502,
        crate::domain::CharacterId::from_bytes(id(102)).map_err(debug)?,
        id(chat_world_fixture::RECIPIENT_ACCOUNT),
        id(42),
        alternate,
    )
    .await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await?;
    let coordinator = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(&h, &authority);
    owner.premium_coordinator = Some(&coordinator);
    deps.initialize(&owner).await;
    let peer = peer_deps.owner_from(&h.root, &peer_node, &authority);
    peer_deps.initialize(&peer).await;

    let mut a = deps.admitted;
    a.item_fence = item_fence_of(
        FreshAdmissionStore::from_root(h.root.clone())
            .current_session(a.game_session_id)
            .await?,
    );
    a.first_entry = FirstEntryOutcome::Positioned;
    let mut b = peer_deps.admitted;
    assert_ne!(a.world_id, b.world_id);
    assert_ne!(a.channel_id, b.channel_id);
    let selected = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[
            chat::CAPABILITY_CHAT_V1,
            vip::CAPABILITY_VIP_V1,
            vip_presence::CAPABILITY_VIP_PRESENCE_V1,
        ],
    )
    .ok_or("VIP capability selection")?;
    assert!(selected.contains(vip_presence::CAPABILITY_VIP_PRESENCE_V1));
    assert!(owner.states.chat.relay().is_none());
    assert!(peer.states.chat.relay().is_none());
    a.continuity.selected_capabilities = selected;
    b.continuity.selected_capabilities = selected;

    let sender: String = sqlx::query_scalar(
        "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?;
    let recipient = chat_world_fixture::RECIPIENT_NAME;

    call(&peer, &mut b, MainCharacter, 0, "", &[], 1).await?;
    call(&owner, &mut a, FriendInvite, 0, recipient, &[], 1).await?;
    let incoming = call(&peer, &mut b, FriendsQuery, 0, "", &[], 1).await?;
    let stale = incoming["account_friends"][0]["handle"]
        .as_u64()
        .ok_or("incoming handle")?;
    assert_eq!(incoming["account_friends"][0]["state"], "incoming");

    call(&peer, &mut b, FriendInvitationBlock, 1, &sender, &[], 1).await?;
    let blocked = call(&peer, &mut b, FriendsQuery, 0, "", &[], 1).await?;
    assert_eq!(blocked["account_friends"], serde_json::json!([]));
    call(&peer, &mut b, FriendAccept, stale, "", &[], 7).await?;
    call(&owner, &mut a, FriendInvite, 0, alternate, &[], 10).await?;
    call(&peer, &mut b, FriendInvitationBlock, 0, &sender, &[], 1).await?;

    let view = call(&peer, &mut b, FriendsQuery, 0, "", &[], 1).await?;
    assert_eq!(
        view["account_friends"],
        serde_json::json!([]),
        "unblocking does not restore a request"
    );
    call(&owner, &mut a, FriendInvite, 0, recipient, &[], 1).await?;
    let incoming = call(&peer, &mut b, FriendsQuery, 0, "", &[], 1).await?;
    let b_handle = incoming["account_friends"][0]["handle"]
        .as_u64()
        .ok_or("replacement handle")?;
    assert_ne!(b_handle, stale);
    call(&peer, &mut b, FriendAccept, b_handle, "", &[], 1).await?;
    let accepted = call(&owner, &mut a, FriendsQuery, 0, "", &[], 1).await?;
    let a_handle = accepted["account_friends"][0]["handle"]
        .as_u64()
        .ok_or("accepted handle")?;
    assert_eq!(accepted["account_friends"][0]["state"], "friend");
    assert_eq!(accepted["account_friends"][0]["main_character"], recipient);

    call(&peer, &mut b, FriendDisclosure, 0, "", &[1], 1).await?;
    let hidden = call(&owner, &mut a, FriendsQuery, 0, "", &[], 1).await?;
    assert!(hidden["account_friends"][0]["main_character"].is_null());
    let lookup = call(&owner, &mut a, FriendPublicMain, 0, recipient, &[], 1).await?;
    assert!(lookup["public_main_character"].is_null());

    call(&owner, &mut a, FriendGroup, a_handle, "", &[1], 1).await?;
    let hidden = call(&owner, &mut a, FriendsQuery, 0, "", &[], 1).await?;
    assert_eq!(hidden["account_friends"][0]["group"], 1);
    assert!(
        hidden["account_friends"][0]["main_character"].is_null(),
        "the discloser's group controls access"
    );
    call(&peer, &mut b, FriendGroup, b_handle, "", &[1], 1).await?;
    let shared = call(&owner, &mut a, FriendsQuery, 0, "", &[], 1).await?;
    assert_eq!(shared["account_friends"][0]["main_character"], recipient);
    let lookup = call(&owner, &mut a, FriendPublicMain, 0, recipient, &[], 1).await?;
    assert!(
        lookup["public_main_character"].is_null(),
        "group disclosure is private"
    );

    call(&peer, &mut b, FriendRevoke, b_handle, "", &[], 1).await?;
    let revoked = call(&owner, &mut a, FriendsQuery, 0, "", &[], 1).await?;
    assert_eq!(revoked["account_friends"], serde_json::json!([]));
    call(&peer, &mut b, FriendDisclosure, 1, "", &[1], 1).await?;
    let public = call(&owner, &mut a, FriendPublicMain, 0, alternate, &[], 1).await?;
    assert_eq!(public["public_main_character"], recipient);
    call(&peer, &mut b, FriendDisclosure, 0, "", &[1], 1).await?;
    let private = call(&owner, &mut a, FriendPublicMain, 0, recipient, &[], 1).await?;
    assert!(private["public_main_character"].is_null());

    drop(peer);
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}
