use super::super::chat_world_fixture as world;
use super::super::fixture::{Harness, debug, id, run};
use super::super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::chat::relay::{RelayKey, RelayKeyRing};
use crate::durability::guild_chat_fixture as characters;
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    chat_relay::ChatRelay,
    connection::{AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority},
    logout::LogoutReply,
};
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::{
    channel_switch::CAPABILITY_SOCIAL_CHANNEL_V1,
    chat::{CAPABILITY_CHAT_V1, ChatLine},
    guild::CAPABILITY_GUILD_V1,
    logout::LogoutResult,
    party::CAPABILITY_PARTY_V1,
    vip::{CAPABILITY_VIP_V1, COMMAND_TYPE_VIP_LIST},
    vip_presence::{self as wire, PresenceEntry, Status},
    world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
};
use std::{sync::Arc, time::Duration};
use tokio::time::Instant;

use super::{commands, progression};

#[test]
fn sw2_vip_presence_renews_online_and_only_legacy_gets_chat_notice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| run(scenario).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "VIP presence thread panicked")?
        .map_err(Into::into)
}

async fn scenario(admin: String) -> TestResult {
    reset();
    for social in [true, false] {
        let h = Harness::create_with_admission_seed(admin.clone(), "sw2_vip_presence", true, false)
            .await?;
        prepare_current_session(&h).await?;
        {
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut deps = Dependencies::new()?;
            let mut fence = super::super::fixture::fence(1)?.item_fence();
            fence.character_lease_generation = 2;
            deps.admitted.item_fence = Some(fence);
            {
                let mut runtime = deps.runtime.lock().await;
                runtime
                    .initialize_first_entry_position(deps.actor)
                    .map_err(debug)?;
                runtime
                    .bind_attacker_lease(
                        deps.actor,
                        deps.admitted.game_session_id,
                        crate::foundation::CharacterLease::new(
                            crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                            fence.character_lease_generation,
                        )
                        .map_err(debug)?,
                    )
                    .map_err(debug)?;
            }
            deps.admitted.first_entry = FirstEntryOutcome::Positioned;
            let mut supported = vec![
                CAPABILITY_WORLD_SPATIAL_ENTITIES,
                CAPABILITY_CHAT_V1,
                CAPABILITY_VIP_V1,
                wire::CAPABILITY_VIP_PRESENCE_V1,
            ];
            if social {
                supported.extend([
                    CAPABILITY_GUILD_V1,
                    CAPABILITY_PARTY_V1,
                    CAPABILITY_SOCIAL_CHANNEL_V1,
                ]);
            }
            let mut admitted = deps.admitted;
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &supported)
                    .ok_or("VIP presence selection")?;
            assert_eq!(
                admitted
                    .continuity
                    .selected_capabilities
                    .contains(CAPABILITY_SOCIAL_CHANNEL_V1),
                social
            );

            let owner = deps.owner(&h, &authority);
            deps.initialize(&owner).await;
            let ring = RelayKeyRing::new(vec![RelayKey::new(1, 0, [37; 32])]).map_err(debug)?;
            let options = h.root.chat_relay_connect_options().ok_or("relay options")?;
            let relay = Arc::new(ChatRelay::new(ring, id(42), options).map_err(debug)?);
            owner.states.chat.install_relay(relay.clone());
            let stop = CancellationToken::new();
            let listener = relay.run(&owner.states.chat, &stop);
            let exercise = async {
                let result = async {
                    while !relay.is_ready() {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                    characters::historical_character(
                        &h.pool,
                        501,
                        crate::domain::CharacterId::from_bytes(id(world::RECIPIENT)).map_err(debug)?,
                        id(world::RECIPIENT_ACCOUNT),
                        id(42),
                        world::RECIPIENT_NAME,
                    ).await?;
                    let add = commands::named(1, world::RECIPIENT_NAME);
                    let added = commands::run(&owner, &mut admitted, COMMAND_TYPE_VIP_LIST, &add).await?;
                    let added = commands::fields(&added)?;
                    assert_eq!(added["code"], 1);
                    let entry = added["number"].as_u64().ok_or("VIP entry")?;
                    let edit = commands::edit(entry);
                    let edited = commands::run(&owner, &mut admitted, COMMAND_TYPE_VIP_LIST, &edit).await?;
                    assert_eq!(commands::fields(&edited)?["code"], 1);
                    sqlx::query("UPDATE game_vip_consents SET consent=2 WHERE inviter_character_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid")
                        .bind(id(41).as_slice())
                        .bind(id(world::RECIPIENT).as_slice())
                        .execute(&h.pool)
                        .await?;
                    owner.states.chat.vip.forget(admitted.game_session_id);
                    assert_eq!(observe(&owner, admitted, Status::Offline).await?.status, Status::Offline);
                    assert!(owner.states.chat.knows(admitted.game_session_id));
                    owner.states.chat.drain(admitted.game_session_id);

                    let (node, target) = world::admit_existing_second_node(&h).await?;
                    let mut target_owner = target.owner(&h, &authority);
                    target_owner.holder = &node;
                    target_owner.states.chat.install_relay(relay.clone());
                    progression::initialize(&target_owner, target.admitted).await?;
                    target.initialize(&target_owner).await;
                    let target_character = oteryn_protocol_oteryn::CharacterId::decode(&id(world::RECIPIENT)).map_err(debug)?;
                    target_owner.vip_presence_publish_target(target_character, Some(target.admitted.game_session_id)).await;
                    let online = observe(&owner, admitted, Status::Online).await?;
                    let received_at = Instant::now();
                    assert!(online.announce);
                    assert_eq!(online.confirmed_for_ms, wire::CONFIRMED_FOR_MS);
                    assert_notice(&owner, admitted, social, "in");
                    if social {
                        assert_eq!(online.channel, Some(*target.admitted.channel_id.as_bytes()));
                        let expires = received_at + Duration::from_millis(u64::from(online.confirmed_for_ms));
                        tokio::time::sleep_until(expires - Duration::from_millis(750)).await;
                        let renewed = tokio::time::timeout_at(
                            expires - Duration::from_millis(100),
                            observe(&owner, admitted, Status::Online),
                        ).await??;
                        assert_eq!(renewed.channel, online.channel);
                        assert_eq!(renewed.confirmed_for_ms, online.confirmed_for_ms);
                        assert!(!renewed.announce);
                    } else {
                        assert_eq!(online.channel, None);
                    }
                    assert_eq!(target_owner.logout(target.admitted).await, LogoutReply::Result(LogoutResult::Accepted));
                    let offline = observe(&owner, admitted, Status::Offline).await?;
                    assert!(offline.announce);
                    assert_eq!(offline.channel, None);
                    assert_notice(&owner, admitted, social, "out");
                    Ok::<(), Box<dyn std::error::Error>>(())
                }.await;
                stop.cancel();
                result
            };
            // A stopped relay stays pending for its serving owner, so only the exercise ends.
            tokio::time::timeout(Duration::from_secs(90), async {
                tokio::select! {
                    result = exercise => result,
                    () = listener => Err("VIP presence relay ended".into()),
                }
            })
            .await??;
        }
        h.cleanup().await?;
    }
    Ok(())
}

async fn observe(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    status: Status,
) -> TestResult<PresenceEntry> {
    loop {
        if let Some(payload) = owner.vip_presence_refresh(admitted).await
            && let Some(entry) = wire::decode(&payload)
                .map_err(debug)?
                .entries
                .into_iter()
                .next()
            && entry.status == status
        {
            return Ok(entry);
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn assert_notice(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    social: bool,
    verb: &str,
) {
    let chat = owner.states.chat.drain(admitted.game_session_id);
    if social {
        assert!(chat.is_empty(), "513 already displays the typed notice");
    } else {
        assert!(matches!(&chat[..], [ChatLine::Private { text, .. }]
            if text == &format!("{} has logged {verb}.", world::RECIPIENT_NAME)));
    }
}
