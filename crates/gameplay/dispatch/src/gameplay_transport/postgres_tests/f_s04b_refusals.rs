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
use std::{cell::Cell, future::Future, sync::Arc, time::Duration};

#[test]
fn private_chat_refusals_never_publish_and_only_room_commands_record_receipts() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        run(async |admin| {
            reset();
            let h = Harness::create_with_admission_seed(admin, "s04b_refusals", true, false).await?;
            h.run_case(async |h| {
                prepare_current_session(h).await?;
                {
                    let (foreign_node, foreign) = world::admit_second_node_on_world(h, id(99)).await?;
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
                    let mut owner = sender.owner(h, &authority);
                    owner.premium_coordinator = Some(&premium);
                    let mut target = foreign.owner(h, &authority);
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

                    check_invitation_limit(h, &owner, sender.admitted, room).await?;

                    let keys = RelayKeyRing::new(vec![RelayKey::new(1, 0, [19; 32])]).map_err(debug)?;
                    let options = h.root.chat_relay_connect_options().ok_or("relay endpoint")?;
                    let relay = Arc::new(ChatRelay::new_for_chat_fixture(keys, id(42), options).map_err(debug)?);
                    owner.states.chat.install_relay(relay.clone());
                    let stop = CancellationToken::new();
                    let mut listener = std::pin::pin!(relay.run(&owner.states.chat, &stop));
                    let phase = Cell::new("relay readiness");
                    let mut scenario = std::pin::pin!(async {
                        while !relay.is_ready() {
                            tokio::time::sleep(Duration::from_millis(10)).await;
                        }
                        phase.set("private speech and mute refusals");
                        // Crystal 201189f8 src/game/game.cpp:6861-6866 resolves the named player before delivering.
                        assert_eq!(dispatch(&owner, sender.admitted, 106, &tell).await?, refuse(ChatDisposition::NotOnline));
                        assert!(target.chat_next_bound(foreign.admitted, &mut 64).await.is_none());

                        let signing = Signing::new()?;
                        signing.bootstrap(h).await?;
                        let now = u64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis())?;
                        let mute = signing.request(2, &signing.config.newest_activation_sha256, 120, now,
                            Action::Mute { character_id: hex(fence.character_id.as_bytes()), duration_ms: "60000".into() });
                        let signed = signing.sign(&canonical(&mute)?, false)?;
                        test_clock::set(Some((now, now)));
                        let accepted = owner.root.submit_staff(owner.character, owner.holder, fence, signed, false, || test_clock::get().flatten())
                            .await?.ok_or("staff mute reply")?;
                        assert_eq!(oteryn_protocol_oteryn::staff::decode_result(&accepted)?.disposition, 1);
                        let muted = ChatIntentResult { disposition: ChatDisposition::Muted, wait_seconds: 60 };
                        assert_eq!(dispatch(&owner, sender.admitted, 107, &tell).await?, muted);
                        assert_eq!(dispatch(&owner, sender.admitted, 108, &channel_speech).await?, muted);
                        test_clock::set(Some((now + 60_000, now + 60_000)));
                        assert_eq!(dispatch(&owner, sender.admitted, 108, &channel_speech).await?, muted);
                        assert_eq!(dispatch(&owner, sender.admitted, 109, &ChatIntent::PrivateChannel(Room::Leave { channel_id: room })).await?, refuse(ChatDisposition::Ok));
                        assert_eq!(dispatch(&owner, sender.admitted, 110, &channel_speech).await?, refuse(ChatDisposition::NotInvited));
                        test_clock::set(None);
                        phase.set("full-world room capacity");
                        check_world_room_limit(h, &owner, sender.admitted).await?;

                        phase.set("publication audit");
                        sqlx::query("SELECT pg_notify($1,'sender barrier'),pg_notify($2,'foreign barrier')")
                            .bind(&relay_channel).bind(&foreign_channel).execute(&h.pool).await?;
                        assert_eq!(audit.recv().await?.payload(), "sender barrier");
                        assert_eq!(audit.recv().await?.payload(), "foreign barrier");
                        assert!(owner.chat_next_bound(sender.admitted, &mut 64).await.is_none());
                        assert!(target.chat_next_bound(foreign.admitted, &mut 64).await.is_none());
                        let receipts: Vec<(String, i32)> = sqlx::query_as(
                            "SELECT command_id::text, wait_seconds FROM game_private_chat_receipts WHERE command_id < 200 ORDER BY command_id",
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
                    })).await.map_err(|_| {
                        format!("private chat refusals timed out during {}", phase.get())
                    })??;
                }
                Ok(())
            }).await?;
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

async fn check_invitation_limit(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    room: u16,
) -> TestResult {
    use super::private_channel_peers::active_peer;
    use oteryn_protocol_oteryn::chat::private_channel::{
        MAX_INVITED_PRIVATE_CHANNELS, MAX_PRIVATE_CHANNEL_INVITES,
    };

    // Crystal 201189f8 src/creatures/interactions/chat.cpp:50-54 inserts one invitation per
    // player. The 16-place bound is Oteryn's CHATPM-RL-01 in chat-private-channel-world-v1.md.
    assert_eq!(MAX_PRIVATE_CHANNEL_INVITES, 16);
    let fence = admitted.item_fence.ok_or("invitation owner fence")?;
    let mut invited = Vec::new();
    let mut peers = Vec::new();
    for offset in 0..=u8::try_from(MAX_PRIVATE_CHANNEL_INVITES)? {
        let name = format!("Invite {}", char::from(b'A' + offset));
        peers.push(active_peer(h, owner, fence, 600 + u32::from(offset), id(42), &name).await?);
        let command = 200 + u64::from(offset);
        let invite = ChatIntent::PrivateChannel(Room::Invite { name: name.clone() });
        if usize::from(offset) == MAX_PRIVATE_CHANNEL_INVITES {
            assert_eq!(
                dispatch(owner, admitted, command, &invite).await?,
                refuse(ChatDisposition::Rejected)
            );
        } else {
            assert_eq!(
                dispatch(owner, admitted, command, &invite).await?,
                refuse(ChatDisposition::Ok)
            );
            invited.push(name);
        }
    }
    assert_eq!(
        dispatch(
            owner,
            admitted,
            217,
            &ChatIntent::PrivateChannel(Room::Invite {
                name: "Invite A".into()
            })
        )
        .await?,
        refuse(ChatDisposition::Ok)
    );
    let members: Vec<String> = sqlx::query_scalar(
        "SELECT r.name FROM game_private_chat_members m
         JOIN game_private_chat_participants p USING (game_session_id)
         JOIN game_character_roots r USING (character_id)
         WHERE m.channel_id=$1 AND NOT m.joined ORDER BY r.name",
    )
    .bind(i32::from(room))
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(members, invited);
    let quota_receipt: (i16, i32) = sqlx::query_as(
        "SELECT disposition, wait_seconds FROM game_private_chat_receipts WHERE command_id=216",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(quota_receipt, (9, 0));

    // CHATPM-RL-02 also limits how many channels a single invitee may hold.
    assert_eq!(MAX_INVITED_PRIVATE_CHANNELS, 16);
    assert_eq!(
        dispatch(
            owner,
            admitted,
            218,
            &ChatIntent::PrivateChannel(Room::Exclude {
                name: "Invite P".into(),
            })
        )
        .await?,
        refuse(ChatDisposition::Ok),
    );
    let candidate = peers.pop().ok_or("candidate session")?;
    for (index, peer) in peers.into_iter().enumerate() {
        let channel = 300 + i32::try_from(index)?;
        sqlx::query(
            "INSERT INTO game_private_chat_channels(world_id,channel_id,owner_session_id)
             VALUES(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid)",
        )
        .bind(id(42).as_slice())
        .bind(channel)
        .bind(peer.game_session_id.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
        sqlx::query(
            "INSERT INTO game_private_chat_members(world_id,channel_id,game_session_id)
             VALUES(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid)",
        )
        .bind(id(42).as_slice())
        .bind(channel)
        .bind(candidate.game_session_id.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    }
    let invite = ChatIntent::PrivateChannel(Room::Invite {
        name: "Invite Q".into(),
    });
    assert_eq!(
        dispatch(owner, admitted, 219, &invite).await?,
        refuse(ChatDisposition::Rejected)
    );
    assert_eq!(
        sqlx::query(
            "DELETE FROM game_private_chat_members WHERE channel_id=300 AND game_session_id=encode($1,'hex')::uuid",
        ).bind(candidate.game_session_id.as_bytes().as_slice()).execute(&h.pool).await?.rows_affected(),
        1
    );
    assert_eq!(
        dispatch(owner, admitted, 220, &invite).await?,
        refuse(ChatDisposition::Ok)
    );
    let rooms: Vec<i32> = sqlx::query_scalar(
        "SELECT channel_id FROM game_private_chat_members WHERE game_session_id=encode($1,'hex')::uuid ORDER BY channel_id",
    ).bind(candidate.game_session_id.as_bytes().as_slice()).fetch_all(&h.pool).await?;
    let expected: Vec<i32> = std::iter::once(i32::from(room)).chain(301..316).collect();
    assert_eq!(rooms, expected);
    Ok(())
}

async fn check_world_room_limit(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    // Crystal 201189f8 src/creatures/interactions/chat.cpp:458-472 assigns the first free
    // slot in 100..=9999. Seed the missing occupied slots with retained owner sessions
    // so the production cleanup and allocator both see a full World.
    // These synthetic owners only supply occupancy rows. Skip Character
    // creation and projection triggers while seeding them. The RETURNING
    // joins link each row to the parent actually inserted in this transaction.
    let mut seed = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *seed)
        .await?;
    sqlx::query(r#"
WITH source AS (
    SELECT r.*, s.runtime_scope_channel_id AS channel
    FROM game_character_roots r JOIN game_durability_reconnect_sessions s USING (character_id)
    WHERE s.game_session_id = encode($1,'hex')::uuid AND s.session_state = 2
), slots AS (
    SELECT n AS channel_id,
        ('00000000-5400-7000-8000-' || lpad(to_hex(n), 12, '0'))::uuid AS account_id,
        ('00000000-5401-7000-8000-' || lpad(to_hex(n), 12, '0'))::uuid AS character_id,
        ('00000000-5402-7000-8000-' || lpad(to_hex(n), 12, '0'))::uuid AS session_id,
        'Capacity ' || chr(65 + n / 676) || chr(65 + n / 26 % 26) || chr(65 + n % 26) AS name
    FROM generate_series(100, 9999) AS n, source
    WHERE NOT EXISTS (SELECT 1 FROM game_private_chat_channels c WHERE c.world_id = source.world_id AND c.channel_id = n)
), accounts AS (
    INSERT INTO game_character_account_guards (account_id)
    SELECT account_id FROM slots RETURNING account_id
), characters AS (
    INSERT INTO game_character_roots (
        character_id, account_id, world_id, lifecycle, character_revision, profile_revision,
        ruleset_revision, content_revision, starter_template_revision, name, sex, creation_vocation
    )
    SELECT slots.character_id, accounts.account_id, source.world_id, 1, 1, source.profile_revision,
        source.ruleset_revision, source.content_revision, source.starter_template_revision,
        slots.name, source.sex, source.creation_vocation
    FROM slots JOIN accounts USING (account_id) CROSS JOIN source
    RETURNING character_id, account_id, world_id
), sessions AS (
    INSERT INTO game_durability_reconnect_sessions (
        game_session_id, account_id, character_id, world_id, runtime_scope_kind,
        runtime_scope_world_id, runtime_scope_channel_id, control_loss_epoch,
        original_grace_deadline, predecessor_generation, character_lease_generation,
        scope_ownership_generation, current_generation, session_state
    )
    SELECT slots.session_id, characters.account_id, characters.character_id, characters.world_id,
        1, characters.world_id, source.channel, 1,
        floor(extract(epoch FROM clock_timestamp()))::bigint + 120, 1, 1, 1, 1, 1
    FROM slots JOIN characters USING (character_id) CROSS JOIN source
    RETURNING game_session_id, world_id, character_id
), participants AS (
    INSERT INTO game_private_chat_participants (game_session_id, world_id, character_id, connection_generation, enabled)
    SELECT game_session_id, world_id, character_id, 1, true FROM sessions
    RETURNING game_session_id, world_id
), rooms AS (
    INSERT INTO game_private_chat_channels (world_id, channel_id, owner_session_id)
    SELECT participants.world_id, slots.channel_id, participants.game_session_id
    FROM participants JOIN slots ON slots.session_id = participants.game_session_id
    RETURNING world_id, channel_id, owner_session_id
)
INSERT INTO game_private_chat_members (world_id, channel_id, game_session_id, joined, joined_at_micros)
SELECT world_id, channel_id, owner_session_id, true, floor(extract(epoch FROM clock_timestamp()) * 1000000)::bigint
FROM rooms;
    "#)
    .bind(admitted.game_session_id.as_bytes().as_slice())
    .execute(&mut *seed)
    .await?;
    seed.commit().await?;
    let world = admitted.world_id.as_bytes();
    let occupied: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_private_chat_channels WHERE world_id=encode($1,'hex')::uuid",
    )
    .bind(world.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(occupied, 9_900);

    let create = ChatIntent::PrivateChannel(Room::Create);
    assert_eq!(
        dispatch(owner, admitted, 300, &create).await?,
        refuse(ChatDisposition::ChatUnavailable)
    );
    assert_eq!(
        sqlx::query(
            "DELETE FROM game_private_chat_channels WHERE world_id=encode($1,'hex')::uuid AND channel_id=9999",
        )
        .bind(world.as_slice())
        .execute(&h.pool)
        .await?
        .rows_affected(),
        1
    );
    assert_eq!(
        dispatch(owner, admitted, 300, &create).await?,
        refuse(ChatDisposition::ChatUnavailable)
    );
    assert_eq!(
        dispatch(owner, admitted, 301, &create).await?,
        refuse(ChatDisposition::Ok)
    );
    let projection = owner
        .private_channel_list(admitted)
        .await
        .ok_or("room projection at capacity")?;
    assert_eq!(projection.own_channel, Some(9_999));
    let receipts: Vec<(String, i16)> = sqlx::query_as(
        "SELECT command_id::text, disposition FROM game_private_chat_receipts WHERE command_id >= 300 ORDER BY command_id",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(receipts, [("300".into(), 8), ("301".into(), 1)]);
    Ok(())
}
