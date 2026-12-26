use super::party_membership_fixtures::{Step, roundtrip};
use crate::bestiary_postgres_harness::{
    CHANNEL, Harness, TestResult, WORLD, configured_admin, debug, id, runtime,
};
use crate::foundation::{ChannelId, ChannelRuntimeV1, WorldId};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::SelectedCapabilities,
    connection::{AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, SessionContinuity},
    party_command::SessionPartyView,
};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_protocol_oteryn::{party::*, world_spatial_entities::EntityRef};
use tokio::sync::Mutex;

fn postgres(
    name: &'static str,
    body: impl AsyncFnOnce(
        &Harness,
        &ComposedFreshAdmission<'_, '_, '_>,
        &mut [AdmittedSession],
        &[EntityRef],
    ) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    postgres_owner(name, false, async move |h, owner, sessions, targets| {
        body(h, owner, sessions, targets).await
    })
}

fn postgres_owner(
    name: &'static str,
    combat: bool,
    body: impl AsyncFnOnce(
        &Harness,
        &mut ComposedFreshAdmission<'_, '_, '_>,
        &mut [AdmittedSession],
        &[EntityRef],
    ) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        runtime()?.block_on(async move {
            let h = Harness::create(admin, name, false).await?;
            let result = with_party_owner(
                &h,
                combat,
                matches!(name, "f_s01_kill_handoff" | "f_s01_lost_party_replies"),
                body,
            )
            .await;
            h.cleanup().await?;
            result?;
            println!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        })
    })
}

async fn with_party_owner(
    h: &Harness,
    combat: bool,
    recovering: bool,
    body: impl AsyncFnOnce(
        &Harness,
        &mut ComposedFreshAdmission<'_, '_, '_>,
        &mut [AdmittedSession],
        &[EntityRef],
    ) -> TestResult,
) -> TestResult {
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let recovery_source = if recovering {
        Some(
            super::house_transfer_fixtures::RecoverySource::start_on(&h.root, &h.node, None)
                .await?,
        )
    } else {
        None
    };
    let owners = crate::world_party_runtime_postgres_cases::FreshPlayerOwners {
        root: h.root.clone(),
        node: h.node.clone(),
        recovery: &h.recovery,
    };
    let mut currents = Vec::new();
    let players = [(60, 63, 70), (61, 64, 71), (62, 65, 72), (66, 67, 73)];
    let player_count = if combat { players.len() } else { 3 };
    for &(character, account, session) in &players[..player_count] {
        let (current, _) =
            crate::world_party_runtime_postgres_cases::committed_fresh_player_from_source_owned(
                &owners,
                character,
                account,
                session,
                now,
                recovery_source.as_ref().map(|_| "platform-test"),
            )
            .await?;
        currents.push(current);
    }
    let seal = h.recovery.seal_current().map_err(debug)?;
    let recovery = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let channel = ChannelId::decode(&id(CHANNEL)).map_err(debug)?;
    let activation = combat.then(|| {
        crate::content::native_gameplay::test_support::activated_with_loot_tables(
            world,
            Some(include_bytes!("../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json").as_slice()),
        )
    });
    let (room, channel_pin) = if let Some((_, pin)) = &activation {
        let room = pin.qualified_room().clone();
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            room.map_revision_digest(),
            (2, 11, -7),
        );
        sqlx::query(
            "INSERT INTO game_control_scope_grants(control_role,world_id,channel_id,operation)
                     VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)",
        )
        .bind(world.as_bytes().as_slice())
        .bind(channel.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
        sqlx::query(
            "SELECT game_content_record_activation(encode($1,'hex')::uuid,
                     encode($2,'hex')::uuid,$3::text::numeric,NULL,$4,$5,$6)",
        )
        .bind(world.as_bytes().as_slice())
        .bind(channel.as_bytes().as_slice())
        .bind(channel_pin.activation_sequence().to_string())
        .bind(channel_pin.server_artifact_digest().as_slice())
        .bind(channel_pin.client_artifact_digest().as_slice())
        .bind(channel_pin.frame_binding_digest().as_slice())
        .execute(&h.pool)
        .await?;
        (room, channel_pin)
    } else {
        (
            crate::content::qualify_native_entry_room(world).map_err(debug)?,
            ChannelContentPin::test(world),
        )
    };
    let active = activation
        .as_ref()
        .and_then(|(controller, _)| controller.active());
    let native = active.and_then(|active| active.native_gameplay());
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        h.node.fact().node_id(),
        h.node.fact().registration_revision(),
        1,
        1,
        "runtime-scope-assignment:1",
        if combat { 8 } else { 5 },
        channel_pin,
    )
    .map_err(debug)?;
    if let Some(native) = native {
        use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let mut spawns = Vec::new();
        for (key, y) in [
            ("oteryn:creature.rat", 11),
            ("oteryn:creature.cave_rat", 12),
        ] {
            let policy = runtime.companion_policy(key).map_err(debug)?;
            spawns.push((
                vec![(1, y, -7)],
                60_000,
                5_000,
                key.to_owned(),
                u64::try_from(policy.maximum_health)?,
            ));
        }
        runtime.realize_activation_spawns(spawns).map_err(debug)?;
    }
    let mut admitted = Vec::new();
    for current in &currents {
        let session = current.current_game_session_id();
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        admitted.push(AdmittedSession {
            game_session_id: session,
            world_id: world,
            channel_id: channel,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::Positioned,
            controller: None,
            continuity: SessionContinuity::FRESH,
            item_fence: crate::gameplay_transport::item_fence_of(*current),
        });
    }
    let entities = runtime.visible_entities().players;
    let targets: Vec<_> = entities
        .iter()
        .map(|p| EntityRef {
            identity: p.actor.placement_identity(),
            generation: p.generation,
        })
        .collect();
    let content = crate::world_runtime::ReferenceContentGeneration::from_content(room.door())
        .map_err(debug)?;
    let door_fence = crate::world_runtime::ScopeContentGenerationFence::for_test(
        currents[0].current_runtime_scope(),
        currents[0].current_scope_generation(),
        content,
    );
    let door = Mutex::new(
        crate::world_runtime::bind_native_entry_door(
            room.door(),
            &door_fence,
            currents[0].current_runtime_scope(),
            currents[0].current_scope_generation(),
        )
        .map_err(debug)?,
    );
    let descriptor=crate::native_admission_source::descriptor::ProducerDescriptor::new("platform-test".into(),("127.0.0.1".into(),1),"source.test".into(),"source.test".into(),
        vec![rustls::pki_types::CertificateDer::from(include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/ca.der").to_vec())],
        vec![rustls::pki_types::CertificateDer::from(include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client.der").to_vec())],
        rustls::pki_types::PrivateKeyDer::try_from(include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client-key.der").to_vec())?).map_err(debug)?;
    let default_evidence =
        crate::gameplay_transport::fresh_evidence::FreshEvidenceSource::new(descriptor);
    let evidence = recovery_source
        .as_ref()
        .map_or(&default_evidence, |source| &source.evidence);
    let default_spells = crate::spell::cast::v1_spell_book().map_err(debug)?;
    let spells = native.map_or(&default_spells, |native| native.spell_book());
    let achievements =
        crate::achievement_catalogue::AchievementCatalogue::embedded().map_err(debug)?;
    let charms =
        crate::content::charm_source::CanonicalCharmCatalogue::embedded().map_err(debug)?;
    let runtime = Mutex::new(runtime);
    let required_capabilities =
        crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
            &[], currents[0].current_runtime_scope(), 1, "policy-1",
            crate::gameplay_transport::world_required_capabilities::offered_for_scope(false, None),
        ).map_err(debug)?;
    let mut owner = crate::gameplay_transport::composed_test_owner::ComposedTestOwner {
        root: &h.root,
        character: &recovery,
        holder: &h.node,
        evidence,
        world_id: world,
        channel_id: channel,
        required_capabilities,
        runtime: &runtime,
        door: &door,
        spells,
        achievements: &achievements,
        imported_charms: &charms,
        room: &room,
    }
    .build();
    owner.active_generation = active;
    if combat {
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&room));
    }
    for session in &mut admitted {
        session.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[6, CAPABILITY_PARTY_V1])
                .ok_or("party offer")?;
    }
    body(h, &mut owner, &mut admitted, &targets).await
}

// Member, invitation, party receipt and audit counts are independent of the transport result.
async fn footprint(h: &Harness) -> TestResult<(i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_party_members),
                (SELECT count(*) FROM game_party_invitations),
                (SELECT count(*) FROM game_world_party_receipts),
                (SELECT count(*) FROM game_world_party_audit_outbox)",
    )
    .fetch_one(&h.pool)
    .await?)
}

async fn disposition(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: AdmittedSession,
    command: u64,
    intent: PartyIntent,
) -> TestResult<PartyDisposition> {
    let payload = encode_party_intent(intent).map_err(debug)?;
    let result = owner
        .party_command(
            session,
            command,
            COMMAND_TYPE_PARTY_INTENT,
            &payload,
            &mut SessionPartyView::default(),
        )
        .await
        .ok_or("registered party intent")?;
    Ok(decode_party_result(&result).map_err(debug)?.disposition)
}

#[test]
fn malformed_unnegotiated_and_invalid_party_commands_have_no_membership_effects() -> TestResult {
    postgres(
        "f_s01_invalid_party_commands",
        async |h, owner, sessions, targets| {
            assert_eq!(footprint(h).await?, (0, 0, 0, 0));
            let selected = sessions[0].continuity.selected_capabilities;
            sessions[0].continuity.selected_capabilities =
                SelectedCapabilities::select(owner.offered_capabilities(), &[6])
                    .ok_or("old selection")?;
            assert!(
                roundtrip(owner, &mut sessions[0], &[Step::Invite(targets[1])])
                    .await?
                    .is_empty()
            );
            sessions[0].continuity.selected_capabilities = selected;
            assert!(
                roundtrip(owner, &mut sessions[0], &[Step::Malformed])
                    .await?
                    .is_empty()
            );
            assert_eq!(footprint(h).await?, (0, 0, 0, 0));

            let command = sessions[0].continuity.next_command_id;
            let mut unknown = targets[1];
            unknown.generation += 1;
            assert_eq!(
                disposition(owner, sessions[0], command, PartyIntent::Invite(unknown)).await?,
                PartyDisposition::NotVisible
            );
            assert_eq!(
                disposition(
                    owner,
                    sessions[0],
                    command + 1,
                    PartyIntent::PassLeadership(1)
                )
                .await?,
                PartyDisposition::NotMember
            );
            assert_eq!(
                disposition(
                    owner,
                    sessions[0],
                    command + 2,
                    PartyIntent::Invite(targets[0])
                )
                .await?,
                PartyDisposition::NotVisible
            );
            assert_eq!(footprint(h).await?, (0, 0, 0, 0));

            // Fail the receipt write after the writer has attempted to create the party
            // and invitation. The same transaction must roll back those writes too.
            sqlx::raw_sql(
                "CREATE FUNCTION refuse_s01_receipt() RETURNS trigger LANGUAGE plpgsql
                 AS $$ BEGIN RAISE EXCEPTION 'S01 receipt unavailable'; END; $$;
                 CREATE TRIGGER refuse_s01_receipt BEFORE INSERT ON game_world_party_receipts
                 FOR EACH ROW EXECUTE FUNCTION refuse_s01_receipt()",
            )
            .execute(&h.pool)
            .await?;
            assert_eq!(
                disposition(
                    owner,
                    sessions[0],
                    command + 3,
                    PartyIntent::Invite(targets[1])
                )
                .await?,
                PartyDisposition::Unavailable
            );
            assert_eq!(footprint(h).await?, (0, 0, 0, 0));
            assert_eq!(h.count("game_parties").await?, 0);
            Ok(())
        },
    )
}

async fn submit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: AdmittedSession,
    view: &mut SessionPartyView,
    command: u64,
    intent: Option<PartyIntent>,
) -> TestResult<PartyResult> {
    let (command_type, payload) = match intent {
        Some(intent) => (
            COMMAND_TYPE_PARTY_INTENT,
            encode_party_intent(intent).map_err(debug)?,
        ),
        None => (COMMAND_TYPE_PARTY_QUERY, Vec::new()),
    };
    let response = owner
        .party_command(session, command, command_type, &payload, view)
        .await
        .ok_or("registered party command")?;
    decode_party_result(&response).map_err(|error| debug(error).into())
}

#[test]
fn competing_party_accepts_commit_only_one_membership() -> TestResult {
    postgres(
        "f_s01_competing_accepts",
        async |h, owner, sessions, targets| {
            let (first, second) = tokio::join!(
                disposition(owner, sessions[0], 1, PartyIntent::Invite(targets[2])),
                disposition(owner, sessions[1], 1, PartyIntent::Invite(targets[2])),
            );
            assert_eq!(first?, PartyDisposition::Ok);
            assert_eq!(second?, PartyDisposition::Ok);
            assert_eq!(footprint(h).await?, (2, 2, 2, 2));

            let mut first_view = SessionPartyView::default();
            let mut second_view = SessionPartyView::default();
            let roster = submit(owner, sessions[2], &mut first_view, 1, None).await?;
            let other = submit(owner, sessions[2], &mut second_view, 2, None).await?;
            assert_eq!(roster, other);
            assert_eq!(roster.invitations.len(), 2);
            let (first, second) = tokio::join!(
                submit(
                    owner,
                    sessions[2],
                    &mut first_view,
                    3,
                    Some(PartyIntent::Accept(roster.invitations[0].handle))
                ),
                submit(
                    owner,
                    sessions[2],
                    &mut second_view,
                    4,
                    Some(PartyIntent::Accept(roster.invitations[1].handle))
                ),
            );
            let first = first?.disposition;
            let second = second?.disposition;
            assert!(
                matches!(
                    (first, second),
                    (PartyDisposition::Ok, PartyDisposition::AlreadyInParty)
                        | (PartyDisposition::AlreadyInParty, PartyDisposition::Ok)
                ),
                "competing accept outcomes: {first:?}, {second:?}",
            );
            assert_eq!(footprint(h).await?, (3, 1, 4, 4));
            let invited = sessions[2].item_fence.ok_or("invitee fence")?.character_id;
            let members: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_party_members WHERE uuid_send(character_id)=$1",
            )
            .bind(invited.as_bytes().as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(members, 1);
            assert_eq!(
                disposition(owner, sessions[0], 2, PartyIntent::Invite(targets[2])).await?,
                PartyDisposition::NotVisible,
            );
            assert_eq!(footprint(h).await?, (3, 1, 5, 5));
            let roster = submit(
                owner,
                sessions[2],
                &mut SessionPartyView::default(),
                5,
                None,
            )
            .await?;
            assert_eq!(roster.members.len(), 2);
            assert_eq!(
                roster.members.iter().filter(|member| member.leader).count(),
                1
            );
            Ok(())
        },
    )
}

#[test]
fn accepting_a_live_invitation_to_a_full_party_records_only_the_refusal() -> TestResult {
    postgres("f_s01_full_party", async |h, owner, sessions, targets| {
        assert_eq!(
            disposition(owner, sessions[0], 1, PartyIntent::Invite(targets[1])).await?,
            PartyDisposition::Ok
        );
        // Seed offline members only. The leader and live invitation came from the owner.
        let leader = sessions[0].item_fence.ok_or("leader fence")?.character_id;
        let inserted = sqlx::query(
            "WITH party AS (
                SELECT p.party_id, i.seq AS invitation_seq
                FROM game_parties p JOIN game_party_invitations i USING (party_id)
                WHERE uuid_send(p.leader_character_id)=$1
            ), members AS (
                INSERT INTO game_character_roots (
                    character_id,account_id,world_id,lifecycle,character_revision,
                    profile_revision,ruleset_revision,content_revision,starter_template_revision,name
                )
                SELECT game_character_uuid_v7(),account_id,world_id,lifecycle,character_revision,
                    profile_revision,ruleset_revision,content_revision,starter_template_revision,
                    'Party Reserve ' || chr(65+n/26) || chr(65+n%26)
                FROM game_character_roots CROSS JOIN generate_series(1,$2::integer) n
                WHERE uuid_send(character_id)=$1
                RETURNING character_id
            )
            INSERT INTO game_party_members (character_id,party_id,seq,presence_state)
            SELECT character_id,party_id,invitation_seq+row_number() OVER (ORDER BY character_id),3
            FROM members CROSS JOIN party",
        ).bind(leader.as_bytes().as_slice()).bind(i32::try_from(MAX_PARTY_MEMBERS - 1)?)
            .execute(&h.pool).await?.rows_affected();
        assert_eq!(inserted, u64::try_from(MAX_PARTY_MEMBERS - 1)?);
        let full = i64::try_from(MAX_PARTY_MEMBERS)?;
        assert_eq!(footprint(h).await?, (full, 1, 1, 1));
        let result = roundtrip(owner, &mut sessions[1], &[Step::Query, Step::Accept]).await?;
        assert_eq!(result[0].invitations.len(), 1);
        assert_eq!(
            result[1],
            PartyResult::refused(PartyDisposition::NotInvited)
        );
        assert_eq!(footprint(h).await?, (full, 1, 2, 2));
        Ok(())
    })
}

fn record_party_payload(kind: &str, payload: &[u8]) {
    if std::env::var_os("OTERYN_RECORD_F_S01").is_some() {
        println!("F_S01_RECORD {kind} {payload:?}");
    }
}

#[derive(Clone, Copy)]
enum LostPartyReply {
    Accept,
    Pass([u8; 16]),
}

async fn replace_transport_generation(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
    use crate::gameplay_transport::connection::{ControlLossResult, ControllerBinding};
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use ed25519_dalek::{Signer, SigningKey};

    let mut previous = *admitted;
    let store = crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone());
    let current = store.current_session(previous.game_session_id).await?;
    let character = previous
        .item_fence
        .ok_or("reconnect character")?
        .character_id;
    let account: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(account_id) FROM game_character_roots WHERE uuid_send(character_id)=$1",
    )
    .bind(character.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    let account_id: [u8; 16] = account.try_into().map_err(|_| "reconnect account UUID")?;
    previous.controller = Some(ControllerBinding {
        transport: current.current_transport().ok_or("predecessor transport")?,
        account_id,
    });
    assert_eq!(
        owner
            .lose_control_for_cause(previous, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded,
    );

    // Retarget the existing recovery-source fixture credential to this admitted
    // party member. Sign with the fixture producer's test key and use its real
    // recovery authority and the production ClientResume route.
    let nonce = previous.game_session_id.as_bytes()[0];
    let fixture_token = RecoverySource::token(nonce)?;
    let mut parts = fixture_token.split('.');
    let header = parts.next().ok_or("recovery header")?;
    let payload = parts.next().ok_or("recovery payload")?;
    let mut claims: serde_json::Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload)?)?;
    claims["account_id"] = crate::gameplay_transport::canonical_uuid(&account_id).into();
    claims["character_id"] = crate::gameplay_transport::canonical_uuid(character.as_bytes()).into();
    claims["attempt_ref"] = crate::gameplay_transport::canonical_uuid(&id(nonce)).into();
    let signed = format!(
        "{header}.{}",
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims)?)
    );
    let signature = SigningKey::from_bytes(&[23; 32]).sign(signed.as_bytes());
    let token = format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature.to_bytes()));
    let resumed = resume_same_session(
        owner,
        previous.game_session_id,
        &token,
        nonce,
        previous.continuity.selected_capabilities.as_slice(),
    )
    .await?;
    assert_eq!(resumed.game_session_id, previous.game_session_id);
    assert_eq!(resumed.runtime_actor, previous.runtime_actor);
    assert_eq!(
        resumed.continuity.connection_generation,
        previous.continuity.connection_generation + 1
    );
    assert_eq!(
        resumed.continuity.next_command_id,
        previous.continuity.next_command_id
    );
    assert!(
        store
            .resumed_history(resumed.game_session_id)
            .await?
            .is_some()
    );
    *admitted = resumed;
    Ok(())
}

async fn lose_reply_and_replay(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    action: LostPartyReply,
) -> TestResult {
    use super::party_membership_fixtures::read_live_frame;
    use crate::foundation::{MessageType, decode_wire_envelope};
    use crate::gameplay_transport::{
        connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted},
        tcp_tls::write_frame,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
    };
    use tokio::io::AsyncWriteExt;

    async fn exchange(
        client: &mut tokio::io::DuplexStream,
        session: AdmittedSession,
        command_id: u64,
        command_type: u32,
        payload: &[u8],
    ) -> TestResult<(CommandStatus, Vec<u8>)> {
        use super::party_membership_fixtures::read_live_frame;
        let generation = session.continuity.connection_generation;
        let frame = encode_client_command(
            generation,
            &ClientCommandValue {
                command_id,
                command_type,
                payload,
            },
        )
        .map_err(debug)?;
        write_frame(client, &frame).await?;
        loop {
            let frame = read_live_frame(client, generation).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                let result = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(result.command_id, command_id);
                return Ok((result.status, result.payload.to_vec()));
            }
        }
    }

    let mut pending = None;
    for replay in [false, true] {
        if replay {
            replace_transport_generation(h, owner, admitted).await?;
        }
        let session = *admitted;
        let (mut server, mut client) = tokio::io::duplex(16_384);
        let serving =
            async move { serve_admitted(&mut server, session, owner, IDLE_LIVENESS).await };
        let driving = async {
            loop {
                let frame =
                    read_live_frame(&mut client, session.continuity.connection_generation).await?;
                if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                    == MessageType::SnapshotCommit
                {
                    break;
                }
            }
            if let Some((id, intent)) = pending {
                let (status, reply) = exchange(
                    &mut client,
                    session,
                    id,
                    COMMAND_TYPE_PARTY_INTENT,
                    &encode_party_intent(intent).map_err(debug)?,
                )
                .await?;
                assert_eq!(status, CommandStatus::DuplicateReplay);
                assert_eq!(
                    decode_party_result(&reply).map_err(debug)?,
                    PartyResult::refused(PartyDisposition::Ok)
                );
            } else {
                let query_id = session.continuity.next_command_id;
                let (status, reply) = exchange(
                    &mut client,
                    session,
                    query_id,
                    COMMAND_TYPE_PARTY_QUERY,
                    &[],
                )
                .await?;
                assert_eq!(status, CommandStatus::Accepted);
                let roster = decode_party_result(&reply).map_err(debug)?;
                if matches!(action, LostPartyReply::Accept) {
                    record_party_payload("invited", &reply);
                }
                let intent = match action {
                    LostPartyReply::Accept => {
                        PartyIntent::Accept(roster.invitations.first().ok_or("invitation")?.handle)
                    }
                    LostPartyReply::Pass(target) => {
                        let handle = crate::gameplay_transport::party_command::party_member_handle(
                            session, target,
                        )
                        .ok_or("member handle")?;
                        assert!(roster.members.iter().any(|member| member.handle == handle));
                        PartyIntent::PassLeadership(handle)
                    }
                };
                let id = query_id + 1;
                // The test peer acts as the transport relay. Consume the result frame so
                // the server has sent it, then disconnect before delivering its payload.
                let dropped = exchange(
                    &mut client,
                    session,
                    id,
                    COMMAND_TYPE_PARTY_INTENT,
                    &encode_party_intent(intent).map_err(debug)?,
                )
                .await?;
                record_party_payload(
                    match action {
                        LostPartyReply::Accept => "accept",
                        LostPartyReply::Pass(_) => "pass",
                    },
                    &dropped.1,
                );
                pending = Some((id, intent));
            }
            client.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (end, result) = tokio::time::timeout(
            std::time::Duration::from_secs(30),
            super::fixture::join_two(serving, driving),
        )
        .await?;
        result?;
        let ConnectionEnd::AdmittedThenDisconnected(current) = end else {
            return Err(format!("party peer ended: {end:?}").into());
        };
        *admitted = current;
    }
    Ok(())
}

#[test]
fn losing_accept_and_pass_replies_replays_success_without_rewriting_the_roster() -> TestResult {
    postgres(
        "f_s01_lost_party_replies",
        async |h, owner, sessions, targets| {
            let invite = roundtrip(owner, &mut sessions[0], &[Step::Invite(targets[1])]).await?;
            assert_eq!(invite[0].disposition, PartyDisposition::Ok);
            lose_reply_and_replay(h, owner, &mut sessions[1], LostPartyReply::Accept).await?;
            assert_eq!(footprint(h).await?, (2, 0, 2, 2));
            let joined = roundtrip(owner, &mut sessions[1], &[Step::Query]).await?;
            assert_eq!(joined[0].members.len(), 2);
            assert!(joined[0].invitations.is_empty());
            record_party_payload("joined", &encode_party_result(&joined[0]).map_err(debug)?);
            let member = *sessions[1]
                .item_fence
                .ok_or("member fence")?
                .character_id
                .as_bytes();
            lose_reply_and_replay(h, owner, &mut sessions[0], LostPartyReply::Pass(member)).await?;
            assert_eq!(footprint(h).await?, (2, 0, 3, 3));
            // Set the stored preference as in the shared shield fixture. With no
            // committed combat activity, the reconnecting observer sees blinking shields.
            sqlx::query("UPDATE game_parties SET shared_xp_enabled=true, revision=revision+1")
                .execute(&h.pool)
                .await?;
            let policy_revision = h.readiness_world_policy_revision().await?;
            sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,$2)")
                .bind(id(WORLD).as_slice()).bind(&policy_revision).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,$2,2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'party-skull-fixture')")
                .bind(id(WORLD).as_slice()).bind(&policy_revision).execute(&h.pool).await?;
            let results = roundtrip(owner, &mut sessions[1], &[Step::Query]).await?;
            let roster = &results[0];
            assert!(roster.shared_xp_enabled);
            record_party_payload("passed", &encode_party_result(roster).map_err(debug)?);
            assert_eq!(roster.members.len(), 2);
            let mut observer = sessions[1];
            observer.continuity.selected_capabilities =
                SelectedCapabilities::select(owner.offered_capabilities(), &[6, 42, 134])
                    .ok_or("party icon selection")?;
            let icons = owner.observe_party_skull(observer).await.map_err(debug)?;
            for (target, shield) in targets.iter().zip([7, 8, 0]) {
                assert_eq!(
                    icons
                        .iter()
                        .find(|icon| icon.entity == *target)
                        .map(|icon| icon.shield),
                    Some(shield),
                );
            }
            record_party_payload(
                "icons",
                &oteryn_protocol_oteryn::party_skull::encode_party_icons(&icons).map_err(debug)?,
            );
            assert_eq!(
                roster
                    .members
                    .iter()
                    .filter(|entry| entry.leader)
                    .map(|entry| entry.handle)
                    .collect::<Vec<_>>(),
                vec![
                    crate::gameplay_transport::party_command::party_member_handle(
                        sessions[1],
                        member
                    )
                    .ok_or("leader handle")?
                ],
            );
            Ok(())
        },
    )
}

#[test]
fn a_captured_kill_across_a_transport_handoff_awards_each_party_member_once() -> TestResult {
    postgres_owner(
        "f_s01_kill_handoff",
        true,
        async |h, owner, sessions, targets| {
            use crate::gameplay_transport::kill_reward::{DrainOutcome, TakeOutcome};
            use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
            let _events = test_clock::set(Schedule::default(), 0);
            let death =
                capture_shared_rat_kill(h, owner, sessions, targets, &["monk", "knight"]).await?;
            let principal = death.facts.principal.session;
            assert_eq!(h.count("game_party_kill_xp_receipts").await?, 0);

            let player = sessions
                .iter_mut()
                .find(|player| player.game_session_id == principal)
                .ok_or("killing session")?;
            let predecessor = *player;
            replace_transport_generation(h, owner, player).await?;
            assert_eq!(
                disposition(owner, predecessor, 500, PartyIntent::Invite(targets[2])).await?,
                PartyDisposition::Unavailable,
            );
            assert_eq!(
                owner.drain_kill_rewards(principal).await,
                DrainOutcome::Drained
            );
            let read = || {
                sqlx::query_as::<_, (Vec<u8>, bool, i64, i64, Vec<u8>)>(
                    "SELECT uuid_send(character_id), shared, raw_share, xp_awarded,
                        uuid_send(reward_occurrence_id)
                 FROM game_party_kill_xp_members ORDER BY character_id",
                )
                .fetch_all(&h.pool)
            };
            let before = read().await?;
            assert_eq!(before.len(), 2);
            let expected = sessions[..2]
                .iter()
                .map(|member| member.item_fence.ok_or("party member item fence"))
                .map(|fence| fence.map(|fence| fence.character_id.as_bytes().to_vec()))
                .collect::<Result<std::collections::BTreeSet<_>, _>>()?;
            assert_eq!(
                before
                    .iter()
                    .map(|award| award.0.clone())
                    .collect::<std::collections::BTreeSet<_>>(),
                expected
            );
            // Crystal 201189f8 data/events/scripts/party.lua:73–91: ceil(5*1.35/2)=4.
            // The live level-one fixture adds an equal low-level bonus after the split.
            assert!(
                before
                    .iter()
                    .all(|award| award.1 && award.2 == 4 && award.3 == 8),
                "{before:?}"
            );
            assert_ne!(before[0].4, before[1].4);

            let permit = owner.optional_spell_lane_permit().await.ok_or("XP lane")?;
            let _replay = owner
                .settle_party_experience(&permit, &death)
                .await
                .map_err(debug)?;
            assert_eq!(read().await?, before);
            assert_eq!(h.count("game_party_kill_xp_receipts").await?, 1);
            assert_eq!(h.count("game_character_xp_receipts").await?, 2);
            assert!(matches!(
                owner
                    .states
                    .attack
                    .lock()
                    .await
                    .kills()
                    .take(principal, death.facts.principal.lease_generation),
                TakeOutcome::Empty
            ));
            Ok(())
        },
    )
}

async fn capture_shared_rat_kill(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    sessions: &mut [AdmittedSession],
    targets: &[EntityRef],
    vocations: &[&str],
) -> TestResult<crate::gameplay_transport::kill_reward::PendingKillSettlement> {
    use crate::gameplay_transport::kill_reward::TakeOutcome;
    use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
    let (leader, other) = sessions.split_first_mut().ok_or("party leader")?;
    for (member, target) in other.iter_mut().zip(&targets[1..vocations.len()]) {
        let invite = roundtrip(owner, leader, &[Step::Invite(*target)]).await?;
        assert_eq!(invite[0].disposition, PartyDisposition::Ok);
        let accept = roundtrip(owner, member, &[Step::Query, Step::Accept]).await?;
        assert_eq!(accept[1].disposition, PartyDisposition::Ok);
    }
    sqlx::query("UPDATE game_parties SET shared_xp_enabled=true, revision=revision+1")
        .execute(&h.pool)
        .await?;
    let room = owner
        .owners
        .rooms
        .gate_attack_target()
        .ok_or("combat map")?;
    owner.owners.clock_origin = owner
        .owners
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(150))
        .ok_or("combat clock")?;
    for (index, (player, &vocation)) in sessions.iter_mut().zip(vocations).enumerate() {
        let character = player.item_fence.ok_or("combat item fence")?.character_id;
        sqlx::query(
            "INSERT INTO game_character_equipment_state(character_id,revision)
                     VALUES(encode($1,'hex')::uuid,1)",
        )
        .bind(character.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
        owner.admit_progression_session(player).await;
        let actor = player.runtime_actor.ok_or("combat actor")?;
        let session = player.game_session_id;
        let (facts, build) = super::character_build_fixtures::initialize_build(
            owner,
            session,
            vocation,
            90 + u8::try_from(index)?,
        )
        .await?;
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(&runtime, actor, session, facts, (0, 0), owner.owner_now())
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &build));
    }
    for player in &sessions[..vocations.len()] {
        assert!(
            owner
                .refresh_source_party_presence(
                    player.runtime_actor.ok_or("XP member actor")?,
                    player.game_session_id,
                )
                .await
        );
    }
    for index in (0..vocations.len()).rev() {
        let target_key = if index == 0 {
            "oteryn:creature.rat"
        } else {
            "oteryn:creature.cave_rat"
        };
        let player = sessions[index];
        let actor = player.runtime_actor.ok_or("attacking actor")?;
        let session = player.game_session_id;
        let (target, health_before) = {
            let mut runtime = owner.runtime.lock().await;
            let entry = runtime
                .visible_entities()
                .creatures
                .into_iter()
                .find(|entry| {
                    runtime
                        .companion_snapshot(entry.actor)
                        .is_ok_and(|snapshot| snapshot.state.policy.definition_key == target_key)
                })
                .ok_or("living combat target")?;
            let entity = EntityRef {
                identity: entry.actor.placement_identity(),
                generation: entry.generation,
            };
            // The members before this one hit the same cave rat: whatever their swings rolled,
            // every activity swing starts on a full bar.
            let health = runtime
                .companion_snapshot(entry.actor)
                .map_err(debug)?
                .maximum_health;
            runtime
                .set_test_creature_health(entry.actor, health)
                .map_err(debug)?;
            let command = if index == 0 {
                31
            } else {
                // The activity swing must hurt the cave rat and leave it alive, with a critical
                // hit (10% extra) included; the rat has no defence to soften the swing.
                let states = owner.states.spell_states.lock().await;
                let state = states
                    .get(&runtime, actor, session)
                    .ok_or("activity attacker")?;
                let damage = super::character_build_fixtures::fixture_fist_damage(
                    &runtime,
                    (actor, session),
                    state,
                    entry.actor,
                    owner.owner_now(),
                )?;
                let survivable = 1..=health * 10 / 11 - 1;
                (1..1000)
                    .find(|&command| {
                        damage(command).is_some_and(|(blocked, unblocked)| {
                            survivable.contains(&blocked) && survivable.contains(&unblocked)
                        })
                    })
                    .ok_or("survivable activity swing")?
            };
            assert_eq!(
                owner.states.attack.lock().await.set_target(
                    &runtime,
                    Some(room),
                    actor,
                    session,
                    owner.owner_now(),
                    Some(entity),
                    command,
                ),
                AttackIntentDisposition::Ok,
            );
            (entry.actor, health)
        };
        for attempt in 1..=256 {
            owner.refresh_attack_weapon(actor, session).await;
            owner.drain_auto_attacks().await;
            let runtime = owner.runtime.lock().await;
            let snapshot = runtime
                .companion_snapshot_including_dead(target)
                .map_err(debug)?;
            let mut attack = owner.states.attack.lock().await;
            if index != 0 && snapshot.health < health_before {
                assert!(
                    snapshot.health > 0,
                    "activity swing must leave the cave rat alive"
                );
                assert_eq!(
                    attack.set_target(
                        &runtime,
                        Some(room),
                        actor,
                        session,
                        owner.owner_now(),
                        None,
                        32,
                    ),
                    AttackIntentDisposition::Ok
                );
                break;
            }
            if index == 0 && attack.kills().has_session(session) {
                let lease = player
                    .item_fence
                    .ok_or("capture fence")?
                    .character_lease_generation;
                let TakeOutcome::Taken(taken) = attack.kills().take(session, lease) else {
                    return Err("could not reserve captured death".into());
                };
                let death = taken.entry().ok_or("captured death")?.clone();
                drop(taken);
                return Ok(death);
            }
            assert!(
                attempt < 256,
                "real swing did not reach its condition on {target_key}"
            );
            drop(attack);
            drop(runtime);
            owner.owners.clock_origin = owner
                .owners
                .clock_origin
                .checked_sub(std::time::Duration::from_secs(3))
                .ok_or("swing clock")?;
        }
    }
    Err("missing lethal capture".into())
}

async fn planned_xp(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    death: &crate::gameplay_transport::kill_reward::PendingKillSettlement,
) -> TestResult<(bool, Vec<i64>)> {
    use crate::durability::spell_item_transaction::assert_spell_item_scope_in_transaction;
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("party XP lane")?;
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let binding = runtime.binding();
    let mut tx = h.pool.begin().await?;
    let scope = assert_spell_item_scope_in_transaction(
        &mut tx,
        &permit,
        owner.root,
        owner.character,
        owner.holder,
        binding.runtime_scope(),
        binding.scope_generation().get(),
    )
    .await
    .map_err(debug)?;
    let plan = crate::gameplay_transport::party_xp::plan_shared_xp_in_transaction(
        &mut tx, owner.root, &scope, &runtime, &states, death,
    )
    .await
    .map_err(debug)?;
    tx.rollback().await?;
    Ok((
        plan.shared,
        plan.members.iter().map(|member| member.share).collect(),
    ))
}

#[test]
fn shared_xp_uses_inclusive_crystal_level_distance_and_activity_limits() -> TestResult {
    postgres_owner(
        "f_s01_xp_eligibility",
        true,
        async |h, owner, sessions, targets| {
            use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
            use oteryn_simulation_determinism::{ExactI64, SemanticTimeMicros};
            let _events = test_clock::set(Schedule::default(), 0);
            let mut death =
                capture_shared_rat_kill(h, owner, sessions, targets, &["monk", "monk"]).await?;
            // Use the real captured death, contributor identities and leases. Vary only
            // the eligible base reward and the inputs to the party planner under test.
            death.row = None;
            death.encounter_experience = Some(ExactI64::new(101));
            let at = death.activity_observed_at.ok_or("lethal clock")?.get();
            let lead = sessions[0].item_fence.ok_or("leader fence")?.character_id;
            let ally = sessions[1].item_fence.ok_or("ally fence")?.character_id;
            let actor = sessions[1].runtime_actor.ok_or("ally actor")?;
            let set_level = async |character: crate::domain::CharacterId,
                                   level: i64|
                   -> TestResult {
                // Seed a planner input in this disposable fixture. A production
                // Character can change levels only through a typed XP receipt.
                let mut tx = h.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role = replica")
                    .execute(&mut *tx)
                    .await?;
                let updated = sqlx::query(
                    "UPDATE game_character_progression_state SET level=$2 WHERE uuid_send(character_id)=$1",
                )
                .bind(character.as_bytes().as_slice())
                .bind(level)
                .execute(&mut *tx).await?;
                assert_eq!(updated.rows_affected(), 1);
                tx.commit().await?;
                Ok(())
            };
            set_level(lead, 100).await?;
            let mut old_x = 0_i32;
            // Crystal 201189f8, src/creatures/players/grouping/party.cpp:548–566, 594,
            // 615–621 and config.lua.dist:302–305. Boundaries are ceil(100/1.5)=67,
            // 30 tiles, and 120 seconds inclusive. data/events/scripts/party.lua:73–91
            // multiplies by 1.20, divides by two, then ceilings 60.6 to 61.
            for (level, x, age, expected) in [
                (66, 0, 0, (false, vec![101])),
                (67, 0, 0, (true, vec![61, 61])),
                (67, 30, 0, (true, vec![61, 61])),
                (67, 31, 0, (false, vec![101])),
                (67, 30, 120_000_000, (true, vec![61, 61])),
                (67, 30, 120_000_001, (false, vec![101])),
            ] {
                set_level(ally, level).await?;
                {
                    let mut runtime = owner.runtime.lock().await;
                    let mut position = runtime.read_actor_position(actor).map_err(debug)?;
                    while old_x != x {
                        let dx = (x - old_x).signum();
                        let mut next = position.position();
                        next.x += dx;
                        position = runtime
                            .borrow_movement_position()
                            .commit_cardinal(position, next)
                            .map_err(debug)?;
                        old_x += dx;
                    }
                }
                let cells = death
                    .activity_at_death
                    .as_mut()
                    .ok_or("captured activity")?;
                let cell = cells
                    .iter_mut()
                    .find(|cell| cell.character == *ally.as_bytes())
                    .ok_or("ally committed activity")?;
                cell.at =
                    SemanticTimeMicros::from_micros(at.checked_sub(age).ok_or("activity clock")?);
                assert_eq!(
                    planned_xp(h, owner, &death).await?,
                    expected,
                    "level={level}, x={x}, age_us={age}"
                );
            }
            Ok(())
        },
    )
}

#[test]
fn shared_xp_applies_the_vocation_bonus_before_rounding_each_member_share() -> TestResult {
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
    use oteryn_simulation_determinism::ExactI64;

    // Crystal 201189f8, data/events/scripts/party.lua:73–91, and TibiaWiki
    // https://tibia.fandom.com/wiki/Party#Shared_Experience list +20/35/70/100%.
    // Oteryn qualifies +20/30/60/100% under the Tibia manual policy, documented
    // in social-rules/src/shared_experience_split_tests.rs. Both apply the bonus
    // to the pool before dividing and rounding up each member's share.
    for (tag, vocations, native, crystal_percent, crystal_share) in [
        ("f_s01_xp_one_vocation", ["monk"; 4], 31, 120, 31),
        (
            "f_s01_xp_two_vocations",
            ["monk", "knight", "knight", "knight"],
            33,
            135,
            35,
        ),
        (
            "f_s01_xp_three_vocations",
            ["monk", "knight", "paladin", "paladin"],
            41,
            170,
            43,
        ),
        (
            "f_s01_xp_four_vocations",
            ["monk", "knight", "paladin", "druid"],
            51,
            200,
            51,
        ),
    ] {
        postgres_owner(tag, true, async move |h, owner, sessions, targets| {
            let _events = test_clock::set(Schedule::default(), 0);
            let mut death =
                capture_shared_rat_kill(h, owner, sessions, targets, &vocations).await?;
            death.row = None;
            death.encounter_experience = Some(ExactI64::new(101));
            assert_eq!((101_u64 * crystal_percent).div_ceil(400), crystal_share);
            assert_eq!(
                planned_xp(h, owner, &death).await?,
                (true, vec![native; 4]),
                "{vocations:?}"
            );
            if tag == "f_s01_xp_one_vocation" {
                // ceil(27 × 1.20 / 4) = 9. Flooring the boosted pool first gives 8.
                death.encounter_experience = Some(ExactI64::new(27));
                assert_eq!(planned_xp(h, owner, &death).await?, (true, vec![9; 4]));
            }
            Ok(())
        })?;
    }
    Ok(())
}
