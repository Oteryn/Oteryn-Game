use super::chat_world_fixture as world;
use super::fixture::{Harness, debug, id, run};
use super::staff_fixtures::{Signing, canonical, hex};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::chat::relay::{RelayKey, RelayKeyRing, channel_name};
use crate::durability::staff::rules::Action;
use crate::foundation::{CharacterId, CharacterLease};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    chat_relay::ChatRelay,
    connection::{AdmittedSession, FreshAdmissionAuthority},
    guild_chat::wire,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
    staff::test_clock,
};
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::chat::{
    self, ChatDisposition, ChatIntent, ChatIntentResult,
    private_channel::PrivateChannelIntent as Room,
};
use std::{future::Future, sync::Arc, time::Duration};

#[test]
fn private_chat_refusals_never_publish_and_only_room_commands_record_receipts() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        run(async |admin| {
            reset();
            let h = Harness::create_with_admission_seed(admin, "s04b_refusals", true, false).await?;
            prepare_current_session(&h).await?;
            {
                let (foreign_node, foreign) = world::admit_second_node_on_world(&h, id(99)).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                let mut sender = Dependencies::new()?;
                let mut fence = super::fixture::fence(1)?.item_fence();
                fence.character_lease_generation = 2;
                sender.admitted.item_fence = Some(fence);
                {
                    let mut runtime = sender.runtime.lock().await;
                    runtime.initialize_first_entry_position(sender.actor).map_err(debug)?;
                    runtime.bind_attacker_lease(sender.actor, sender.admitted.game_session_id,
                        CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2).map_err(debug)?
                    ).map_err(debug)?;
                }
                let legacy = SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[6, 7, 42])
                    .ok_or("legacy chat capabilities")?;
                sender.admitted.continuity.selected_capabilities =
                    SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[6, 7, 42, 80])
                        .ok_or("private chat capabilities")?;
                let (consumer, clock, _, _) = purchase_fixture::current(id(40));
                let premium = SpellPremiumCoordinator::new(consumer, Some(clock), None, Some(h.root.clone()));
                let mut owner = sender.owner(&h, &authority);
                owner.premium_coordinator = Some(&premium);
                let mut target = foreign.owner(&h, &authority);
                target.holder = &foreign_node;
                sender.initialize(&owner).await;
                foreign.initialize(&target).await;
                owner.chat_admit(sender.actor, sender.admitted.game_session_id).await;
                target.chat_admit(foreign.actor, foreign.admitted.game_session_id).await;
                owner.private_channel_admit(sender.admitted, true).await;

                let tell = ChatIntent::Private { recipient_name: world::RECIPIENT_NAME.into(), text: "must stay private".into() };
                let relay_channel = channel_name(&crate::durability::guild_chat_fixture::uuid(id(42))).map_err(debug)?;
                let mut audit = sqlx::postgres::PgListener::connect_with(&h.pool).await?;
                audit.listen(&relay_channel).await?;
                let foreign_channel = channel_name(&crate::durability::guild_chat_fixture::uuid(id(99))).map_err(debug)?;
                audit.listen(&foreign_channel).await?;

                let mut unsupported = sender.admitted;
                unsupported.continuity.selected_capabilities = legacy;
                let payload = chat::encode_chat_intent(&ChatIntent::PrivateChannel(Room::Create)).map_err(debug)?;
                assert!(wire::dispatch(&owner, unsupported, sender.actor, 100, &payload).await.is_err());
                let mut payload = chat::encode_chat_intent(&tell).map_err(debug)?;
                payload.pop().ok_or("empty PM fixture")?;
                assert!(wire::dispatch(&owner, sender.admitted, sender.actor, 101, &payload).await.is_err());
                assert_eq!(dispatch(&owner, sender.admitted, 102, &tell).await?, refuse(ChatDisposition::ChatUnavailable));

                assert_eq!(dispatch(&owner, sender.admitted, 103, &ChatIntent::PrivateChannel(Room::Create)).await?, refuse(ChatDisposition::Ok));
                let room = owner.private_channel_list(sender.admitted).await.ok_or("room list")?.own_channel.ok_or("room")?;
                let channel_speech = ChatIntent::PrivateChannel(Room::Say { channel_id: room, text: "must stay in the room".into() });
                assert_eq!(dispatch(&owner, sender.admitted, 104, &channel_speech).await?, refuse(ChatDisposition::ChatUnavailable));
                // Crystal 201189f8 src/creatures/interactions/chat.cpp:458-472 allows one owned room per Premium player.
                assert_eq!(dispatch(&owner, sender.admitted, 105, &ChatIntent::PrivateChannel(Room::Create)).await?, refuse(ChatDisposition::Rejected));

                let keys = RelayKeyRing::new(vec![RelayKey::new(1, 0, [19; 32])]).map_err(debug)?;
                let options = h.root.chat_relay_connect_options().ok_or("relay endpoint")?;
                let relay = Arc::new(ChatRelay::new(keys, id(42), options).map_err(debug)?);
                owner.states.chat.install_relay(relay.clone());
                let stop = CancellationToken::new();
                let mut listener = std::pin::pin!(relay.run(&owner.states.chat, &stop));
                let mut scenario = std::pin::pin!(async {
                    while !relay.is_ready() { tokio::task::yield_now().await; }
                    // Crystal 201189f8 src/game/game.cpp:6861-6866 resolves the named player before delivering.
                    assert_eq!(dispatch(&owner, sender.admitted, 106, &tell).await?, refuse(ChatDisposition::NotOnline));
                    assert!(target.chat_next_bound(foreign.admitted, &mut 64).await.is_none());

                    let signing = Signing::new()?;
                    signing.bootstrap(&h).await?;
                    let now = u64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis())?;
                    let mute = signing.request(2, &signing.config.newest_activation_sha256, 120, now,
                        Action::Mute { character_id: hex(fence.character_id.as_bytes()), duration_ms: "60000".into() });
                    let signed = signing.sign(&canonical(&mute)?, false)?;
                    let accepted = owner.root.submit_staff(owner.character, owner.holder, fence, signed, false, || Some((now, now)))
                        .await?.ok_or("staff mute reply")?;
                    assert_eq!(oteryn_protocol_oteryn::staff::decode_result(&accepted)?.disposition, 1);
                    test_clock::set(Some((now, now)));
                    let muted = ChatIntentResult { disposition: ChatDisposition::Muted, wait_seconds: 60 };
                    assert_eq!(dispatch(&owner, sender.admitted, 107, &tell).await?, muted);
                    assert_eq!(dispatch(&owner, sender.admitted, 108, &channel_speech).await?, muted);
                    test_clock::set(Some((now + 60_000, now + 60_000)));
                    assert_eq!(dispatch(&owner, sender.admitted, 108, &channel_speech).await?, muted);
                    assert_eq!(dispatch(&owner, sender.admitted, 109, &ChatIntent::PrivateChannel(Room::Leave { channel_id: room })).await?, refuse(ChatDisposition::Ok));
                    assert_eq!(dispatch(&owner, sender.admitted, 110, &channel_speech).await?, refuse(ChatDisposition::NotInvited));
                    test_clock::set(None);

                    sqlx::query("SELECT pg_notify($1,'sender barrier'),pg_notify($2,'foreign barrier')")
                        .bind(&relay_channel).bind(&foreign_channel).execute(&h.pool).await?;
                    assert_eq!(audit.recv().await?.payload(), "sender barrier");
                    assert_eq!(audit.recv().await?.payload(), "foreign barrier");
                    assert!(owner.chat_next_bound(sender.admitted, &mut 64).await.is_none());
                    assert!(target.chat_next_bound(foreign.admitted, &mut 64).await.is_none());
                    let receipts: Vec<(String, i32)> = sqlx::query_as(
                        "SELECT command_id::text, wait_seconds FROM game_private_chat_receipts ORDER BY command_id",
                    ).fetch_all(&h.pool).await?;
                    assert_eq!(receipts, [
                        ("103".into(), 0), ("104".into(), 0), ("105".into(), 0),
                        ("108".into(), 60), ("109".into(), 0), ("110".into(), 0)
                    ]);
                    Ok::<_, Box<dyn std::error::Error>>(())
                });
                tokio::time::timeout(Duration::from_secs(90), std::future::poll_fn(|cx| {
                    let _ = listener.as_mut().poll(cx);
                    scenario.as_mut().poll(cx)
                })).await??;
            }
            h.cleanup().await?;
            eprintln!("POSTGRES_CASE_COMPLETED private_chat_refusals_never_publish_and_only_room_commands_record_receipts");
            Ok(())
        }).map_err(|error| error.to_string())
    })?.join().map_err(|_| "private chat refusal scenario panicked")?.map_err(Into::into)
}

fn refuse(disposition: ChatDisposition) -> ChatIntentResult {
    ChatIntentResult {
        disposition,
        wait_seconds: 0,
    }
}

async fn dispatch(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command: u64,
    intent: &ChatIntent,
) -> TestResult<ChatIntentResult> {
    let payload = chat::encode_chat_intent(intent).map_err(debug)?;
    let (result, spell) = wire::dispatch(
        owner,
        admitted,
        admitted.runtime_actor.ok_or("actor")?,
        command,
        &payload,
    )
    .await
    .map_err(|_| format!("wire rejected {intent:?}"))?
    .ok_or("no chat result")?;
    assert!(spell.is_none());
    Ok(result)
}
