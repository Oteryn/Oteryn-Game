//! A07: play the social refusals and visible replies that the feature journeys skip.
use super::*;
use oteryn_dev_client::{ChatDisposition, ChatIntent, ChatLine, DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::chat::{
    line_extended::CAPABILITY_CHAT_PRIVATE_ECHO_V1, private_channel::PrivateChannelIntent as Room,
};
use oteryn_protocol_oteryn::player_report as report;

const ROW: &str = "A07.full";

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(470), verdict::observe(journey(clients)))
            .await
            .unwrap_or_else(|_| Err("journey timed out".into()));
    let (status, detail) = match result {
        Ok(()) => ("PASS", "all-social-steps-observed".to_owned()),
        Err(error) => (
            "FAIL",
            error
                .to_string()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join("-"),
        ),
    };
    evidence(&format!(
        "e2e_all scenario={ROW} status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

#[derive(Default)]
struct Steps(Vec<String>);

impl Steps {
    async fn check<T>(
        &mut self,
        name: &str,
        action: impl Future<Output = TestResult<T>>,
    ) -> Option<T> {
        match tokio::time::timeout(Duration::from_secs(60), action).await {
            Ok(Ok(value)) => {
                evidence(&format!("A07_CHECK step={name} status=PASS"));
                Some(value)
            }
            Ok(Err(error)) => {
                self.fail(name, &error.to_string());
                None
            }
            Err(_) => {
                self.fail(name, "step timed out");
                None
            }
        }
    }

    fn fail(&mut self, name: &str, reason: &str) {
        verdict::record_assertion(name);
        let failure = format!("{name}:{reason}");
        evidence(&format!("A07_GAP {failure}"));
        self.0.push(failure);
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let mut steps = Steps::default();
    if let Err(error) = private_chat(clients, &mut steps).await {
        steps.fail("private-chat-setup", &error.to_string());
    }
    if let Err(error) = reports(clients, &mut steps).await {
        steps.fail("reports-setup", &error.to_string());
    }
    account_gates(clients, &mut steps).await;
    if steps.0.is_empty() {
        Ok(())
    } else {
        Err(steps.0.join("|").into())
    }
}

pub(super) fn own_name(client: &DevClientSession) -> TestResult<String> {
    let entities = client.world_entities().ok_or("world entities missing")?;
    let name = entities
        .iter()
        .find(|entity| entity.entity.identity == *entities.own_identity())
        .and_then(|entity| entity.display_name)
        .ok_or("own display name missing")?;
    Ok(name
        .as_str()
        .map_err(|error| format!("display name: {error:?}"))?
        .to_owned())
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    let (result, reply, _, _) = fixture_logout_retrying_busy(client).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("logout refused: {reply}").into());
    }
    Ok(())
}

async fn chat_command(
    client: &mut DevClientSession,
    intent: ChatIntent,
) -> TestResult<oteryn_dev_client::ChatOutcome> {
    let reply = client.chat(&intent).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("chat command: {reply:?}").into());
    }
    Ok(reply)
}

async fn chat_expect(
    client: &mut DevClientSession,
    intent: ChatIntent,
    expected: ChatDisposition,
) -> TestResult {
    let reply = chat_command(client, intent).await?;
    if reply.disposition != expected {
        return Err(format!("expected {expected:?}, got {reply:?}").into());
    }
    Ok(())
}

async fn room_expect(
    client: &mut DevClientSession,
    intent: Room,
    expected: ChatDisposition,
) -> TestResult {
    chat_expect(client, ChatIntent::PrivateChannel(intent), expected).await
}

fn chat_capabilities() -> Vec<u32> {
    world_join_capabilities(
        &[
            CAPABILITY_CHAT_PRIVATE_ECHO_V1,
            oteryn_protocol_oteryn::character_info::CAPABILITY_CHARACTER_INFO_REFUSAL_V1,
            oteryn_protocol_oteryn::party::CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1,
            oteryn_protocol_oteryn::chat::guild_guest::CAPABILITY_CHAT_GUILD_GUEST_V1,
            oteryn_protocol_oteryn::guild::CAPABILITY_GUILD_BY_NAME_V1,
        ],
        &[],
    )
}

/// Move the peer to an authored tile through a declared position while the owner stays online.
async fn relog_peer(
    clients: &SeamClients<'_>,
    owner: &mut DevClientSession,
    peer: &mut DevClientSession,
    at: TilePos,
    purpose: &str,
) -> TestResult {
    logout(peer).await?;
    character_prep::declare_seeded(ROW, "the listener's position", purpose);
    full_e2ef4::keep_alive(
        owner,
        character_prep::place_released_character(clients, 1, ROW, at, purpose),
    )
    .await?;
    *peer = full_e2ef4::keep_alive(
        owner,
        connect_character_with_capabilities(clients, 0xa8, 1, &chat_capabilities()),
    )
    .await?;
    Ok(())
}

async fn private_chat(clients: &SeamClients<'_>, steps: &mut Steps) -> TestResult {
    let (accounts, characters) = character_prep::dedicated_slots(
        clients,
        &[
            (0, "NODE_BOOT_S04B_FIRST_ACCOUNT"),
            (1, "NODE_BOOT_S04B_SECOND_ACCOUNT"),
        ],
    )
    .await?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::declare_seeded(
        ROW,
        "level 100 knights on the private-chat accounts",
        "tells require level 3, and a known veteran vocation and inventory give independent speech, LOOK and trade witnesses",
    );
    character_prep::prepare_build(clients, 0, 100, "knight").await?;
    character_prep::prepare_build(clients, 1, 100, "knight").await?;

    let supported = chat_capabilities();
    let mut a = connect_character_with_capabilities(clients, 0xa7, 0, &supported).await?;
    let outcome: TestResult = async {
        let mut b = full_e2ef4::keep_alive(
            &mut a,
            connect_character_with_capabilities(clients, 0xa8, 1, &supported),
        )
        .await?;
        if let Err(error) = private_steps(&mut a, &mut b, steps).await {
            steps.fail("private-chat-probes", &error.to_string());
        }
        steps
            .check("guild-guest-room", guild_guest_room(&mut a, &mut b))
            .await;
        steps
            .check("filtered-show-me", filtered_show_me(clients, &mut a))
            .await;
        if let Err(error) = world_steps(clients, &mut a, &mut b, steps).await {
            steps.fail("world-probes", &error.to_string());
        }
        steps.check("logout-private-peer", logout(&mut b)).await;
        Ok(())
    }
    .await;
    steps.check("logout-private-owner", logout(&mut a)).await;
    outcome?;
    steps
        .check("mute-survives-relog", mute_relog(clients))
        .await;
    Ok(())
}

async fn private_steps(
    a: &mut DevClientSession,
    b: &mut DevClientSession,
    steps: &mut Steps,
) -> TestResult {
    use ChatDisposition::{NotInvited, NotOnline, Ok as Accepted, RoomNotOpen};
    const TELL: &str = "A07 addressed tell";
    let sender = own_name(a)?;
    let recipient = own_name(b)?;

    steps
        .check("tell-sender-echo", async {
            let text = TELL;
            chat_expect(
                a,
                ChatIntent::Private {
                    recipient_name: recipient.clone(),
                    text: text.into(),
                },
                Accepted,
            )
            .await?;
            character_prep::await_state(a, "addressed echo in sender chat log", |client, _| {
                let log = client.chat_log()?;
                log.lines()
                    .zip(log.line_extras())
                    .any(|(line, extra)| {
                        matches!(line, ChatLine::Private { speaker_name, text: shown }
                    if speaker_name == &sender && shown == text)
                            && extra.recipient_name.as_deref() == Some(recipient.as_str())
                    })
                    .then_some(())
            })
            .await
        })
        .await;

    communication_steps(b, &sender, TELL, steps).await;

    let channel = steps
        .check("private-room-setup", async {
            a.take_events();
            room_expect(a, Room::Create, Accepted).await?;
            character_prep::await_state(a, "created private channel", |_, events| {
                events.into_iter().find_map(|event| match event {
                    SessionEvent::ChatChannelList(delta) => delta.value.own_channel,
                    _ => None,
                })
            })
            .await
        })
        .await;
    let Some(channel_id) = channel else {
        for name in [
            "private-invite-offline",
            "private-uninvited-join",
            "private-before-join",
            "private-after-leave",
        ] {
            steps.fail(name, "requires created channel");
        }
        return Ok(());
    };

    steps
        .check(
            "private-invite-offline",
            room_expect(
                a,
                Room::Invite {
                    name: "Absent Friend".into(),
                },
                NotOnline,
            ),
        )
        .await;

    steps
        .check(
            "private-uninvited-join",
            room_expect(b, Room::Join { channel_id }, NotInvited),
        )
        .await;

    let invited = steps
        .check("private-invite-setup", async {
            b.take_events();
            room_expect(a, Room::Invite { name: recipient }, Accepted).await?;
            character_prep::await_state(b, "private room invitation", |_, events| {
                events
                    .into_iter()
                    .any(|event| {
                        matches!(event, SessionEvent::ChatChannelList(delta)
                if delta.value.invited.iter().any(|invite|
                    invite.channel_id == channel_id && invite.owner_name == sender))
                    })
                    .then_some(())
            })
            .await
        })
        .await;

    if invited.is_some() {
        steps
            .check(
                "private-before-join",
                room_expect(
                    b,
                    Room::Say {
                        channel_id,
                        text: "A07 before joining".into(),
                    },
                    RoomNotOpen,
                ),
            )
            .await;
        steps
            .check("private-after-leave", async {
                room_expect(b, Room::Join { channel_id }, Accepted).await?;
                room_expect(b, Room::Leave { channel_id }, Accepted).await?;
                room_expect(
                    b,
                    Room::Say {
                        channel_id,
                        text: "A07 after leaving".into(),
                    },
                    RoomNotOpen,
                )
                .await
            })
            .await;
    } else {
        for name in ["private-before-join", "private-after-leave"] {
            steps.fail(name, "requires a visible invitation");
        }
    }
    steps
        .check(
            "private-room-cleanup",
            room_expect(a, Room::Leave { channel_id }, Accepted),
        )
        .await;
    Ok(())
}

async fn submit_report(
    client: &mut DevClientSession,
    request: &report::PlayerReportRequest,
) -> TestResult<report::PlayerReportReply> {
    let payload = report::encode_player_report_request(request)
        .map_err(|error| format!("report encode: {error:?}"))?;
    let reply = character_prep::command_unless_busy(
        client,
        report::CAPABILITY_PLAYER_REPORT_V1,
        report::COMMAND_TYPE_PLAYER_REPORT,
        &payload,
    )
    .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("report status {:?}", reply.status).into());
    }
    report::decode_player_report_reply(&reply.payload)
        .map_err(|error| format!("report reply: {error:?}").into())
}

async fn reports(clients: &SeamClients<'_>, steps: &mut Steps) -> TestResult {
    let fixture =
        character_prep::dedicated_character(clients, "NODE_BOOT_N04_REPORTER_ACCOUNT").await?;
    let scope = fixture.clients(clients);
    let mut client = connect_character(&scope, 0xa9, 0).await?;
    let bug = report::PlayerReportRequest {
        kind: report::KIND_BUG,
        category: 3,
        reason: 0,
        action: 0,
        target: String::new(),
        comment: String::new(),
        map_x: 0,
        map_y: 0,
        map_floor: 0,
    };
    // REPORT1-RL-03 allows a burst of three reports. Distinct comments exercise the limit,
    // independently of the duplicate rule for pending violations.
    steps
        .check("report-burst-refusal", async {
            for index in 1..=4 {
                let request = report::PlayerReportRequest {
                    comment: format!("A07 qualification bug report number {index}"),
                    ..bug.clone()
                };
                let reply = submit_report(&mut client, &request).await?;
                let valid = if index <= 3 {
                    reply.code == report::PlayerReportCode::Accepted
                        && reply.report != 0
                        && reply.wait_seconds == 0
                } else {
                    reply.code == report::PlayerReportCode::RateLimited
                        && reply.report == 0
                        && (1..=60).contains(&reply.wait_seconds)
                };
                if !valid {
                    return Err(format!("report {index}: {reply:?}").into());
                }
            }
            Ok(())
        })
        .await;
    steps
        .check("logout-report-burst", logout(&mut client))
        .await;
    drop(client);

    // Use the other account for the self-report so the burst cannot mask the refusal.
    let mut client = connect_character(clients, 0xaa, 0).await?;
    steps
        .check("report-self-refusal", async {
            let request = report::PlayerReportRequest {
                kind: report::KIND_RULE_VIOLATION,
                category: 0,
                reason: 1,
                target: own_name(&client)?,
                comment: "A07 qualification self report".into(),
                ..bug
            };
            let reply = submit_report(&mut client, &request).await?;
            if reply.code != report::PlayerReportCode::SelfReport
                || reply.report != 0
                || reply.wait_seconds != 0
            {
                return Err(format!("expected SelfReport without a receipt: {reply:?}").into());
            }
            Ok(())
        })
        .await;
    steps.check("logout-report-self", logout(&mut client)).await;
    Ok(())
}

async fn world_steps(
    clients: &SeamClients<'_>,
    a: &mut DevClientSession,
    b: &mut DevClientSession,
    steps: &mut Steps,
) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    if let Err(error) = neighbour_steps(a, b, steps, world, clients).await {
        steps.fail("neighbour-setup", &error.to_string());
    }
    if let Err(error) = trade_steps(a, b, steps, world).await {
        steps.fail("trade-too-far", &format!("trade setup: {error}"));
        steps.fail("trade-walk-away", &format!("trade setup: {error}"));
    }
    steps
        .check(
            "trade-partner-busy",
            trade_partner_busy(clients, a, b, world),
        )
        .await;
    if let Err(error) = npc_dialogue(a, b, steps, world, &metadata.npcs).await {
        steps.fail("npc-bystander-greeting", &format!("Sam approach: {error}"));
        steps.fail("npc-bystander-farewell", &format!("Sam approach: {error}"));
    }
    Ok(())
}

async fn communication_steps(
    recipient: &mut DevClientSession,
    sender: &str,
    text: &str,
    steps: &mut Steps,
) {
    use oteryn_dev_client::client_ui::chat::{ChatPanel, CommunicationList, panel_text};
    let mut panel = ChatPanel::default();
    let incoming = steps.check("communication-live-tell", character_prep::await_state(
        recipient, "recipient's live tell", |client, _| {
            client.chat_log()?.lines().find(|line| matches!(line,
                ChatLine::Private { speaker_name, text: shown } if speaker_name == sender && shown == text
            )).cloned()
        },
    )).await;
    let Some(line) = incoming else {
        steps.fail("ignore-hides-tell", "requires the recipient's live tell");
        steps.fail(
            "whitelist-restores-tell",
            "requires the recipient's live tell",
        );
        return;
    };
    // Use the console edit and presentation owners on a live peer's received line.
    panel.lines.push(line);
    let expected = format!("{sender}: {text}");
    steps
        .check("ignore-hides-tell", async {
            if !panel_text(&panel).contains(&expected)
                || !panel
                    .console
                    .communication
                    .edit(CommunicationList::Ignore, sender, true)
                || panel_text(&panel).contains(text)
            {
                return Err("ignore did not hide the previously visible tell".into());
            }
            Ok(())
        })
        .await;
    steps
        .check("whitelist-restores-tell", async {
            if panel_text(&panel).contains(text)
                || !panel
                    .console
                    .communication
                    .edit(CommunicationList::Whitelist, sender, true)
                || !panel_text(&panel).contains(&expected)
            {
                return Err("whitelist did not restore the ignored tell".into());
            }
            Ok(())
        })
        .await;
}

pub(super) fn own_actor(client: &DevClientSession) -> TestResult<oteryn_dev_client::EntityRef> {
    let entities = client.world_entities().ok_or("entity snapshot missing")?;
    entities
        .iter()
        .find(|entry| entry.entity.identity == *entities.own_identity())
        .map(|entry| entry.entity)
        .ok_or_else(|| "own actor missing".into())
}

async fn walk_to(
    walker: &mut DevClientSession,
    parked: &mut DevClientSession,
    world: &BundleWorld,
    goal: impl Fn(TilePos) -> bool,
) -> TestResult {
    let from = tile(walker.world_spatial().actor_position)?;
    let blocked = visible_blocking_tiles(walker);
    let path = town_actions::town_action_route_avoiding(world, from, goal, true, |at| {
        !blocked.contains(&at)
    })
    .ok_or("no authored route to the required tile")?;
    full_e2ef4::keep_alive(
        parked,
        town_actions::walk_town_actions(walker, world, &path),
    )
    .await
}

fn say(mode: oteryn_dev_client::ChatSpeechMode, text: &str) -> ChatIntent {
    ChatIntent::Say {
        mode,
        text: text.into(),
    }
}

async fn speech_absent(
    speaker: &mut DevClientSession,
    listener: &mut DevClientSession,
    mode: oteryn_dev_client::ChatSpeechMode,
    input: &str,
) -> TestResult {
    use oteryn_dev_client::ChatSpeechMode;
    let actor = own_actor(speaker)?;
    let visible = if mode == ChatSpeechMode::Yell {
        input.to_ascii_uppercase()
    } else {
        input.to_owned()
    };
    chat_expect(speaker, say(mode, input), ChatDisposition::Ok).await?;
    let has_line = |client: &DevClientSession| {
        client.chat_log().is_some_and(|log| {
            log.lines().any(|line| {
                matches!(line, ChatLine::Local { speaker, mode: seen, text, .. }
            if speaker.identity == actor.identity && speaker.generation.get() == actor.generation
                && *seen == mode && (text == &visible ||
                    (mode == ChatSpeechMode::Whisper && text == "pspsps")))
            })
        })
    };
    // Keep the speaker live and first prove their command actually emitted its local echo.
    full_e2ef4::keep_alive(
        listener,
        character_prep::await_state(speaker, "speaker echo", |client, _| {
            has_line(client).then_some(())
        }),
    )
    .await?;
    // A bounded negative observation still consumes wire traffic throughout its window.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        if has_line(listener) {
            return Err(
                format!("out-of-range listener heard {input:?} or its obscured whisper").into(),
            );
        }
        if tokio::time::Instant::now() >= deadline {
            return Ok(());
        }
        listener.service_liveness(Duration::from_millis(50)).await?;
        listener.take_events();
    }
}

async fn neighbour_steps(
    a: &mut DevClientSession,
    b: &mut DevClientSession,
    steps: &mut Steps,
    world: &BundleWorld,
    clients: &SeamClients<'_>,
) -> TestResult {
    use oteryn_dev_client::ChatSpeechMode::{Say, Whisper, Yell};
    let peer_character = clients.characters[1];
    let origin = tile(a.world_spatial().actor_position)?;
    steps
        .check("look-at-player", async {
            walk_to(b, a, world, |at| {
                at.floor == origin.floor
                    && at != origin
                    && at.x.abs_diff(origin.x).max(at.y.abs_diff(origin.y)) <= 1
            })
            .await?;
            look_at_peer(a, b).await
        })
        .await;
    steps
        .check(
            "character-look-denied",
            character_look_denied(a, peer_character),
        )
        .await;

    steps
        .check(
            "character-look-consented",
            consented_look(a, b, peer_character),
        )
        .await;

    steps
        .check("party-journey", async {
            // The Party picker works on a visible adjacent peer, even if LOOK failed.
            walk_to(b, a, world, |at| {
                at.floor == origin.floor
                    && at != origin
                    && at.x.abs_diff(origin.x).max(at.y.abs_diff(origin.y)) <= 1
            })
            .await?;
            Ok(())
        })
        .await;
    if let Err(error) = party_steps(a, b, steps).await {
        for name in [
            "party-joined-notice",
            "party-nonleader-pass",
            "party-peer-chat",
        ] {
            steps.fail(name, &format!("party setup: {error}"));
        }
    }

    steps
        .check("whisper-outside-range", async {
            // Whisper shares the Say rectangle (eight by six) and floor, per the speech owner.
            walk_to(b, a, world, |at| {
                at.floor == origin.floor
                    && ((at.x.abs_diff(origin.x) == 9 && at.y.abs_diff(origin.y) <= 6)
                        || (at.y.abs_diff(origin.y) == 7 && at.x.abs_diff(origin.x) <= 8))
            })
            .await?;
            speech_absent(a, b, Whisper, "A07 out of whisper range").await
        })
        .await;

    steps
        .check("say-other-floor", async {
            // Remain within the horizontal Say rectangle so the floor is the only exclusion.
            walk_to(b, a, world, |at| {
                at.floor != origin.floor
                    && at.x.abs_diff(origin.x) <= 8
                    && at.y.abs_diff(origin.y) <= 6
            })
            .await?;
            speech_absent(a, b, Say, "A07 other floor").await
        })
        .await;

    steps
        .check("yell-outside-floors", async {
            // CHAT-0 uses projected x/y coordinates and a separate floor window for yells.
            // Keep the listener inside the projected 18-by-14 rectangle so only the floor excludes it.
            let floor = -i32::from(origin.floor);
            let (low, high) = match floor {
                0..=5 => (0, 7),
                6 | 7 => (0, floor + 2),
                _ => (floor - 2, (floor + 2).min(15)),
            };
            let excluded = |at: TilePos| {
                let listener = -i32::from(at.floor);
                let offset = floor - listener;
                !(low..=high).contains(&listener)
                    && i32::from(origin.x).abs_diff(i32::from(at.x) - offset) <= 18
                    && i32::from(origin.y).abs_diff(i32::from(at.y) - offset) <= 14
            };
            let spot = (high + 1..=15)
                .filter_map(|listener| i8::try_from(-listener).ok())
                .flat_map(|floor| {
                    (origin.x.saturating_sub(32)..=origin.x.saturating_add(32)).flat_map(move |x| {
                        (origin.y.saturating_sub(32)..=origin.y.saturating_add(32))
                            .map(move |y| TilePos { x, y, floor })
                    })
                })
                .find(|&at| excluded(at) && world.enterable(at))
                .ok_or("no enterable tile below the yell floors in the projected rectangle")?;
            let back = tile(b.world_spatial().actor_position)?;
            // No walk from this town reaches so deep a floor inside the rectangle.
            relog_peer(clients, a, b, spot, "listen below the yell floors").await?;
            let heard = speech_absent(a, b, Yell, "A07 beyond yell floors").await;
            relog_peer(clients, a, b, back, "return beside the speaker").await?;
            heard
        })
        .await;

    steps
        .check("yell-cooldown", async {
            // CHAT0-RL-03 allows one yell per 30 seconds. Both lines use a veteran character.
            chat_expect(b, say(Yell, "A07 first yell"), ChatDisposition::Ok).await?;
            let refused = chat_command(b, say(Yell, "A07 early yell")).await?;
            if refused.disposition != ChatDisposition::Exhausted
                || !(1..=30).contains(&refused.wait_seconds)
            {
                return Err(format!("expected cooldown and positive wait: {refused:?}").into());
            }
            Ok(())
        })
        .await;
    Ok(())
}

async fn look_at_peer(client: &mut DevClientSession, peer: &DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::item_look as wire;
    let target = own_actor(peer)?;
    let name = own_name(peer)?;
    character_prep::await_state(client, "peer in visible entity list", |client, _| {
        client
            .world_entities()?
            .iter()
            .any(|entry| entry.entity == target)
            .then_some(())
    })
    .await?;
    let selection = wire::ItemLookSelection { extended: true };
    let payload = wire::encode_item_look_intent_for(
        wire::ItemLookIntent {
            target: wire::ItemLookTarget::Creature(target),
        },
        selection,
    )
    .map_err(|error| format!("LOOK encode: {error:?}"))?;
    let reply = character_prep::command_unless_busy(
        client,
        wire::ITEM_LOOK_CAPABILITY_ID.ok_or("LOOK capability missing")?,
        wire::ITEM_LOOK_COMMAND_ID.ok_or("LOOK command missing")?,
        &payload,
    )
    .await?;
    let observed = wire::decode_item_look_result_for(&reply.payload, selection)
        .map_err(|error| format!("LOOK decode: {error:?}"))?;
    // Level and vocation were set by character_prep, independently of the LOOK reply.
    let expected = wire::ItemLookResult::Text(format!("You see {name} (Level 100, knight)."));
    if reply.status != CommandStatus::Accepted || observed != expected {
        return Err(format!(
            "LOOK expected {expected:?}, got {observed:?} ({:?})",
            reply.status
        )
        .into());
    }
    Ok(())
}

async fn character_look_denied(client: &mut DevClientSession, character: [u8; 16]) -> TestResult {
    use oteryn_protocol_oteryn::character_info as wire;
    // CharacterInfo LookVisible is tag 4. Physical visibility grants ordinary LOOK only.
    // Character history instead requires the target's accepted VIP consent.
    let mut payload = vec![4];
    payload.extend_from_slice(&character);
    let reply = character_prep::command_unless_busy(
        client,
        wire::CAPABILITY_CHARACTER_INFO_V1,
        wire::COMMAND_TYPE_CHARACTER_INFO,
        &payload,
    )
    .await?;
    if reply.status != CommandStatus::Rejected
        || reply.payload != [wire::CharacterInfoRefusal::AuthorizationDenied as u8]
    {
        return Err(format!("expected character-info authorization denial: {reply:?}").into());
    }
    Ok(())
}

pub(super) async fn party_command(
    client: &mut DevClientSession,
    intent: Option<oteryn_protocol_oteryn::party::PartyIntent>,
    expected: oteryn_protocol_oteryn::party::PartyDisposition,
) -> TestResult<oteryn_protocol_oteryn::party::PartyResult> {
    use oteryn_dev_client::client_runtime::party::PartyCommand;
    use oteryn_protocol_oteryn::party as wire;
    let command = match intent {
        Some(intent) => {
            PartyCommand::intent(intent).map_err(|error| format!("party encode: {error:?}"))?
        }
        None => PartyCommand::query(),
    };
    let reply = character_prep::command_unless_busy(
        client,
        wire::CAPABILITY_PARTY_V1,
        command.kind,
        &command.payload,
    )
    .await?;
    let result = wire::decode_party_result(&reply.payload)
        .map_err(|error| format!("party decode: {error:?}"))?;
    if reply.status != CommandStatus::Accepted || result.disposition != expected {
        return Err(format!(
            "party expected {expected:?}, got {result:?} ({:?})",
            reply.status
        )
        .into());
    }
    Ok(result)
}

async fn party_steps(
    a: &mut DevClientSession,
    b: &mut DevClientSession,
    steps: &mut Steps,
) -> TestResult {
    use oteryn_protocol_oteryn::party::{PartyDisposition, PartyIntent, PartyMembershipChange};
    let leader = own_name(a)?;
    let member = own_name(b)?;
    party_command(
        a,
        Some(PartyIntent::Invite(own_actor(b)?)),
        PartyDisposition::Ok,
    )
    .await?;
    let invite = party_command(b, None, PartyDisposition::Ok)
        .await?
        .invitations
        .into_iter()
        .find(|entry| entry.name == leader)
        .ok_or("expected invitation from the leader")?;
    a.take_events();
    party_command(
        b,
        Some(PartyIntent::Accept(invite.handle)),
        PartyDisposition::Ok,
    )
    .await?;
    let view = party_command(b, None, PartyDisposition::Ok).await?;
    let handle = |name: &str| {
        view.members
            .iter()
            .find(|entry| entry.name == name)
            .map(|entry| entry.handle)
            .ok_or("expected party member handle")
    };
    let leader_handle = handle(&leader)?;

    steps.check("party-joined-notice", async {
        // Handles are recipient-local. The leader's own roster supplies the expected handle.
        let roster = party_command(a, None, PartyDisposition::Ok).await?;
        let member_handle = roster.members.iter().find(|entry| entry.name == member && !entry.leader)
            .ok_or("member absent from leader roster")?.handle;
        character_prep::await_state(a, "leader Joined notice", |_, events| {
        events.into_iter().any(|event| matches!(event, SessionEvent::PartyMembershipNotice(delta)
            if delta.value.change == PartyMembershipChange::Joined && delta.value.member_handle == member_handle
        )).then_some(())
        }).await
    }).await;

    steps
        .check("party-nonleader-pass", async {
            party_command(
                b,
                Some(PartyIntent::PassLeadership(leader_handle)),
                PartyDisposition::NotLeader,
            )
            .await?;
            let view = party_command(b, None, PartyDisposition::Ok).await?;
            if !view
                .members
                .iter()
                .any(|entry| entry.name == leader && entry.leader)
            {
                return Err("refused leadership change altered the roster".into());
            }
            Ok(())
        })
        .await;

    steps
        .check("party-peer-chat", async {
            let text = "A07 party meeting";
            chat_expect(
                b,
                ChatIntent::Party { text: text.into() },
                ChatDisposition::Ok,
            )
            .await?;
            character_prep::await_state(a, "party line visible to the other member", |client, _| {
                client
                    .chat_log()?
                    .lines()
                    .any(|line| {
                        matches!(
                            line, ChatLine::Party { speaker_name, text: visible, .. }
                                if speaker_name == &member && visible == text
                        )
                    })
                    .then_some(())
            })
            .await
        })
        .await;

    steps
        .check("party-cleanup", async {
            party_command(b, Some(PartyIntent::Leave), PartyDisposition::Ok).await?;
            Ok(())
        })
        .await;
    Ok(())
}

async fn trade_offer(
    client: &mut DevClientSession,
    partner: oteryn_dev_client::EntityRef,
    item: u64,
    expected: oteryn_protocol_oteryn::player_trade::ResultCode,
) -> TestResult {
    use oteryn_protocol_oteryn::player_trade as wire;
    let payload = wire::encode_intent(wire::Intent::Offer { partner, item })
        .map_err(|error| format!("trade encode: {error:?}"))?;
    let reply = character_prep::command_unless_busy(
        client,
        wire::CAPABILITY_PLAYER_TRADE_V1,
        wire::COMMAND_TYPE_PLAYER_TRADE_INTENT,
        &payload,
    )
    .await?;
    let result = wire::decode_result(&reply.payload)
        .map_err(|error| format!("trade decode: {error:?}, status={:?}", reply.status))?;
    if reply.status != CommandStatus::Accepted || result != expected {
        return Err(format!(
            "trade expected {expected:?}, got {result:?} ({:?})",
            reply.status
        )
        .into());
    }
    Ok(())
}

async fn trade_steps(
    a: &mut DevClientSession,
    b: &mut DevClientSession,
    steps: &mut Steps,
    world: &BundleWorld,
) -> TestResult {
    use oteryn_protocol_oteryn::player_trade::ResultCode;
    let index = provisioning::item_index()?;
    let rope = provisioning::item_reference(&index, 3003)?;
    let item = a
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == rope)
        })
        .ok_or("no starter rope in backpack")?
        .handle
        .get();
    let partner = own_actor(b)?;
    let at = tile(a.world_spatial().actor_position)?;
    let adjacent = |cell: TilePos| {
        cell.floor == at.floor
            && cell != at
            && cell.x.abs_diff(at.x).max(cell.y.abs_diff(at.y)) <= 1
    };
    // The trade owner allows two tiles. Three keeps the partner in the visible actor picker.
    let distant = |cell: TilePos| {
        cell.floor == at.floor && cell.x.abs_diff(at.x).max(cell.y.abs_diff(at.y)) == 3
    };

    steps
        .check("trade-too-far", async {
            walk_to(b, a, world, distant).await?;
            trade_offer(a, partner, item, ResultCode::TooFar).await
        })
        .await;
    steps
        .check("trade-walk-away", async {
            walk_to(b, a, world, adjacent).await?;
            trade_offer(a, partner, item, ResultCode::Offered).await?;
            let initiated = own_actor(a)?;
            character_prep::await_state(b, "peer pending offer", |client, _| {
                client
                    .session_mut()
                    .player_trade_state()
                    .filter(|state| state.phase == 1 && state.partner == Some(initiated))
            })
            .await?;
            character_prep::await_state(a, "sender pending offer", |client, _| {
                client
                    .session_mut()
                    .player_trade_state()
                    .filter(|state| state.phase == 1 && state.partner == Some(partner))
            })
            .await?;
            walk_to(b, a, world, distant).await?;
            for client in [a, b] {
                character_prep::await_state(
                    client,
                    "walking away closes trade as cancelled",
                    |client, _| {
                        client
                            .session_mut()
                            .player_trade_state()
                            .filter(|state| (state.phase, state.reason) == (4, 2))
                    },
                )
                .await?;
            }
            Ok(())
        })
        .await;
    Ok(())
}

async fn npc_dialogue(
    a: &mut DevClientSession,
    b: &mut DevClientSession,
    steps: &mut Steps,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
) -> TestResult {
    use oteryn_dev_client::ChatSpeechMode::Say;
    let sam = npcs
        .npcs
        .iter()
        .find(|npc| npc.key == "oteryn:npc.sam")
        .ok_or("Sam absent from bundle NPC placements")?;
    let path = |at: TilePos| {
        sam.placements.iter().any(|p| {
            at.floor == p.floor && (1..=2).contains(&at.x.abs_diff(p.x).max(at.y.abs_diff(p.y)))
        })
    };
    walk_to(a, b, world, path).await?;
    let taken = tile(a.world_spatial().actor_position)?;
    walk_to(b, a, world, |at| at != taken && path(at)).await?;
    let actor = full_e2ef4::keep_alive(b, npc_lookup::live_npc(a, world, sam)).await?;
    let customer = own_name(a)?;
    // Sam's greet and farewell in content/dialogues/definitions/dialogues-00500-00858.json.
    // Local chat substitutes PLAYERNAME and retains inline keyword braces.
    for (step, input, expected) in [
        (
            "npc-bystander-greeting",
            "hi",
            format!(
                "Welcome to my shop, adventurer {customer}! I {{trade}} with weapons and armor."
            ),
        ),
        (
            "npc-bystander-farewell",
            "bye",
            format!("Good bye and come again, {customer}."),
        ),
    ] {
        steps.check(step, async {
            chat_expect(a, say(Say, input), ChatDisposition::Ok).await?;
            character_prep::await_state(b, "Sam's dialogue in bystander chat", |client, _| {
                client.chat_log()?.lines().any(|line| matches!(
                    line, ChatLine::Local { speaker, speaker_name, text, .. }
                        if speaker.identity == actor.identity && speaker.generation.get() == actor.generation
                            && speaker_name == "Sam" && text == &expected
                )).then_some(())
            }).await
        }).await;
    }
    Ok(())
}

async fn account_gates(clients: &SeamClients<'_>, steps: &mut Steps) {
    steps
        .check("yell-premium-level-one", async {
            let fixture =
                character_prep::dedicated_character(clients, "NODE_BOOT_N04_REPORTER_ACCOUNT")
                    .await?;
            let scope = fixture.clients(clients);
            let mut client = connect_character(&scope, 0xad, 0).await?;
            let speech = async {
                // The N04 reporter is Premium in node_boot/provision_stack.sh and never hunts.
                // CHAT-0 §6 requires at least level 2 even on a Premium account.
                let level = general_stats::query(&mut client, 1).await?.0.level;
                if level != 1 {
                    return Err(format!(
                        "expected the unlevelled Premium reporter, got level {level}"
                    )
                    .into());
                }
                chat_expect(
                    &mut client,
                    say(
                        oteryn_dev_client::ChatSpeechMode::Yell,
                        "A07 level one yell",
                    ),
                    ChatDisposition::LevelTooLow,
                )
                .await
            }
            .await;
            let cleanup = logout(&mut client).await;
            speech.and(cleanup)
        })
        .await;

    steps
        .check("guild-found-free-account", async {
            use oteryn_protocol_oteryn::guild as wire;
            // E2EF4's EXIVA speaker is a dedicated free account, outside the Premium provision list.
            let fixture =
                character_prep::dedicated_character(clients, "NODE_BOOT_EXIVA_ACCOUNT_ID").await?;
            let scope = fixture.clients(clients);
            let mut client = connect_character(&scope, 0xae, 0).await?;
            let found = async {
                let payload = wire::encode_guild_intent(&wire::GuildIntent::Found {
                    name: "Qualification Social".into(),
                })
                .map_err(|error| format!("guild encode: {error:?}"))?;
                let reply = character_prep::command_unless_busy(
                    &mut client,
                    wire::CAPABILITY_GUILD_V1,
                    wire::COMMAND_TYPE_GUILD_INTENT,
                    &payload,
                )
                .await?;
                let body = wire::decode_guild_intent_result(&reply.payload)
                    .map_err(|error| format!("guild decode: {error:?}"))?;
                // GuildIntentResult uses GuildResult::code() plus one. NotPremium is code 10.
                if reply.status != CommandStatus::Accepted || body.code != 11 {
                    return Err(
                        format!("expected NotPremium, got {body:?} ({:?})", reply.status).into(),
                    );
                }
                Ok(())
            }
            .await;
            let cleanup = logout(&mut client).await;
            found.and(cleanup)
        })
        .await;
}

async fn mute_burst(
    client: &mut DevClientSession,
    label: &str,
) -> TestResult<tokio::time::Instant> {
    use oteryn_dev_client::ChatSpeechMode::Say;
    for index in 0..12 {
        let reply = chat_command(client, say(Say, &format!("A07 {label} flood {index}"))).await?;
        match reply.disposition {
            ChatDisposition::Ok => {}
            ChatDisposition::Muted if reply.wait_seconds > 0 => {
                return Ok(tokio::time::Instant::now()
                    + Duration::from_secs(u64::from(reply.wait_seconds)));
            }
            other => return Err(format!("spam did not produce a valid wait: {other:?}").into()),
        }
    }
    Err("distinct spam lines never produced a mute".into())
}

async fn mute_relog(clients: &SeamClients<'_>) -> TestResult {
    use oteryn_dev_client::ChatSpeechMode::Say;
    let mut client = connect_character(clients, 0xaf, 1).await?;
    let attempt = async {
        let first_until = mute_burst(&mut client, "first").await?;
        // Once the first offence expires the next distinct burst earns a longer mute.
        // The server reports rounded seconds, so leave a second before the next command.
        while tokio::time::Instant::now() < first_until + Duration::from_secs(1) {
            client.service_liveness(Duration::from_millis(50)).await?;
            client.take_events();
        }
        mute_burst(&mut client, "second").await
    }
    .await;
    let old = client.join_snapshot().game_session_id;
    let cleanup = logout(&mut client).await;
    let until = attempt?;
    cleanup?;
    drop(client);

    let mut fresh = connect_character(clients, 0xb0, 1).await?;
    let observed = async {
        if fresh.join_snapshot().game_session_id == old {
            return Err("mute probe requires a fresh admission".into());
        }
        // CHAT0-RL-04 stores the mute across GameSessions. Reject an expired
        // observation window, since it cannot prove the persistence requirement.
        if tokio::time::Instant::now() + Duration::from_secs(1) >= until {
            return Err("fresh admission arrived after the running mute could be observed".into());
        }
        let reply = chat_command(&mut fresh, say(Say, "A07 while still muted")).await?;
        if reply.disposition != ChatDisposition::Muted || reply.wait_seconds == 0 {
            return Err(format!("fresh session lost the running mute: {reply:?}").into());
        }
        Ok(())
    }
    .await;
    let cleanup = logout(&mut fresh).await;
    observed.and(cleanup)
}

/// The ranks are cut every 30 minutes, before this character became a knight. Append it to the
/// published Experience cut in the All and Knight lists; the row proves the filter and Show Me.
/// The other fixture character goes in front of it as a sorcerer, in the All list alone: a server
/// that ignored the filter would show it.
async fn seed_ranked_knight(clients: &SeamClients<'_>, name: &str) -> TestResult {
    character_prep::declare_seeded(
        ROW,
        "the last places of a sorcerer and of the character in the published Experience ranks",
        "the next ranking cut is up to 30 minutes away",
    );
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = db.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let snapshot = sqlx::query_scalar::<_, Option<i64>>(
        "SELECT current_snapshot_id FROM game_world_highscore_heads
         WHERE world_id=encode($1,'hex')::uuid AND category=1",
    )
    .bind(clients.world.as_slice())
    .fetch_optional(&mut *tx)
    .await?
    .flatten()
    .ok_or("no published Experience ranking")?;
    let other: String = sqlx::query_scalar(
        "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[1].as_slice())
    .fetch_one(&mut *tx)
    .await?;
    // Stored list 0 is All and 2 is Knight.
    for (character, name, vocation, filter) in [
        (clients.characters[1], other.as_str(), "sorcerer", 0_i16),
        (clients.characters[0], name, "knight", 0),
        (clients.characters[0], name, "knight", 2),
    ] {
        sqlx::query(
            "DELETE FROM game_world_highscore_rows
             WHERE snapshot_id=$1 AND character_id=encode($2,'hex')::uuid AND filter=$3",
        )
        .bind(snapshot)
        .bind(character.as_slice())
        .bind(filter)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO game_world_highscore_rows
             (snapshot_id,filter,position,rank,character_id,name,vocation,level,
              value_primary,value_progress)
             SELECT $1,$3,COALESCE(max(position),0)+1,COALESCE(max(rank),0)+1,
                    encode($2,'hex')::uuid,$4,$5,COALESCE(min(level),100),
                    COALESCE(min(value_primary),0),0
             FROM game_world_highscore_rows WHERE snapshot_id=$1 AND filter=$3",
        )
        .bind(snapshot)
        .bind(character.as_slice())
        .bind(filter)
        .bind(name)
        .bind(vocation)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn filtered_show_me(clients: &SeamClients<'_>, client: &mut DevClientSession) -> TestResult {
    use oteryn_dev_client::client_runtime::highscores::{self as runtime, wire};
    use oteryn_dev_client::client_ui::highscores as ui;
    let name = own_name(client)?;
    seed_ranked_knight(clients, &name).await?;
    let mut panel = ui::HighscoresPanel::default();
    panel.selected = true;
    // Experience category 1, knight filter 1. The character was prepared as a knight.
    let filter = ui::request(
        &mut panel,
        ui::Action::Filter {
            category: 1,
            vocation: 1,
        },
    )
    .ok_or("client did not submit the Knight filter")?;
    let first = character_prep::command_unless_busy(
        client,
        filter.capability,
        filter.command_type,
        &filter.payload,
    )
    .await?;
    ui::apply_result(&mut panel, &first);
    let mut page = panel.reply.clone().ok_or("filtered ranking absent")?;
    let fixed_snapshot = page.snapshot_id;

    // Independently locate the player through the ranked pages, ignoring the own-page
    // hint used by Show Me. Global rank can differ from position in a vocation filter.
    let (expected_page, expected_row) = loop {
        if let Some(row) = page.rows.iter().find(|row| {
            !row.vocation.eq_ignore_ascii_case("knight")
                && !row.vocation.eq_ignore_ascii_case("elite knight")
        }) {
            return Err(format!("Knight filter returned {} as {}", row.name, row.vocation).into());
        }
        if let Some(row) = page.rows.iter().find(|row| row.name == name) {
            break (page.page, row.clone());
        }
        if !page.has_more
            || page.page >= wire::MAX_HIGHSCORES_LIST_ROWS / wire::MAX_HIGHSCORES_PAGE_ROWS as u32
        {
            return Err("player missing from the published Knight ranks".into());
        }
        let next_page = page.page + 1;
        let query = runtime::command(wire::HighscoresQuery {
            world: None,
            page_count: false,
            details: true,
            category: 1,
            vocation: 1,
            page: next_page,
            snapshot_id: fixed_snapshot,
        })
        .map_err(|error| format!("rank query: {error:?}"))?;
        let reply = character_prep::command_unless_busy(
            client,
            query.capability,
            query.command_type,
            &query.payload,
        )
        .await?;
        if reply.status != CommandStatus::Accepted {
            return Err(format!("rank page {next_page} refused: {:?}", reply.status).into());
        }
        page = wire::decode_highscores_result(&reply.payload)
            .map_err(|error| format!("rank page decode: {error:?}"))?;
        if page.page != next_page || page.category != 1 || page.snapshot_id != fixed_snapshot {
            return Err(format!("rank pagination changed identity: {page:?}").into());
        }
    };

    let show = ui::request(&mut panel, ui::Action::ShowMe)
        .ok_or("Show Me did not issue a filtered ranking request")?;
    let query = wire::decode_highscores_query(&show.payload)
        .map_err(|error| format!("Show Me query: {error:?}"))?;
    if query.vocation != 1
        || query.category != 1
        || query.page != expected_page
        || query.snapshot_id != fixed_snapshot
    {
        return Err(
            format!("Show Me did not select filtered page {expected_page}: {query:?}").into(),
        );
    }
    let response = character_prep::command_unless_busy(
        client,
        show.capability,
        show.command_type,
        &show.payload,
    )
    .await?;
    ui::apply_result(&mut panel, &response);
    if panel.feedback.is_some()
        || response.status != CommandStatus::Accepted
        || !panel
            .reply
            .as_ref()
            .is_some_and(|view| view.page == expected_page && view.rows.contains(&expected_row))
    {
        return Err(format!(
            "Show Me failed to display the independently located rank: {:?}",
            panel.feedback
        )
        .into());
    }
    Ok(())
}

async fn vip_operation(
    client: &mut DevClientSession,
    operation: oteryn_protocol_oteryn::vip::Operation,
    number: u64,
    text: String,
) -> TestResult<oteryn_protocol_oteryn::vip::ResultView> {
    use oteryn_protocol_oteryn::vip as wire;
    let request = wire::Request {
        operation,
        number,
        text,
        icon: 0,
        notify: false,
        groups: Vec::new(),
    };
    let (kind, payload) =
        wire::encode_request(&request).map_err(|error| format!("VIP encode: {error:?}"))?;
    let reply =
        character_prep::command_unless_busy(client, wire::CAPABILITY_VIP_V1, kind, &payload)
            .await?;
    let result =
        wire::decode_result(&reply.payload).map_err(|error| format!("VIP decode: {error:?}"))?;
    if reply.status != CommandStatus::Accepted || result.code != 1 {
        return Err(format!(
            "VIP {operation:?} refused: {:?} code={}",
            reply.status, result.code
        )
        .into());
    }
    Ok(result)
}

async fn consented_look(
    viewer: &mut DevClientSession,
    target: &mut DevClientSession,
    character: [u8; 16],
) -> TestResult {
    use oteryn_protocol_oteryn::{character_info as wire, vip::Operation};
    let requester = own_name(viewer)?;
    let entry = vip_operation(viewer, Operation::Add, 0, own_name(target)?)
        .await?
        .number;
    let observed = async {
        let list = vip_operation(target, Operation::Query, 0, String::new()).await?;
        let view: serde_json::Value = serde_json::from_str(&list.view)?;
        let invite = view["consents"]
            .as_array()
            .and_then(|entries| {
                entries
                    .iter()
                    .find(|entry| entry["name"].as_str() == Some(requester.as_str()))
            })
            .and_then(|entry| entry["handle"].as_u64())
            .ok_or("target did not see viewer's consent request")?;
        vip_operation(target, Operation::Accept, invite, String::new()).await?;
        let mut payload = vec![4];
        payload.extend_from_slice(&character);
        let reply = character_prep::command_unless_busy(
            viewer,
            wire::CAPABILITY_CHARACTER_INFO_V1,
            wire::COMMAND_TYPE_CHARACTER_INFO,
            &payload,
        )
        .await?;
        // QueryVisible with a one-entry page is the LookVisible projection. The leading zero
        // and little-endian level are independent of the response, using the target's fixture.
        let expected = [vec![0], 100_i64.to_le_bytes().to_vec()].concat();
        if reply.status != CommandStatus::Accepted || !reply.payload.starts_with(&expected) {
            return Err(format!(
                "consent failed to reveal the seeded level-100 summary: {reply:?}"
            )
            .into());
        }
        Ok(())
    }
    .await;
    let cleanup = vip_operation(viewer, Operation::Remove, entry, String::new()).await;
    observed.and(cleanup.map(|_| ()))
}

async fn trade_partner_busy(
    clients: &SeamClients<'_>,
    a: &mut DevClientSession,
    b: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult {
    use oteryn_protocol_oteryn::player_trade::{self as wire, ResultCode};
    let fixture =
        character_prep::dedicated_character(clients, "NODE_BOOT_E04_FIRST_ACCOUNT").await?;
    let scope = fixture.clients(clients);
    let mut c = full_e2ef4::keep_alive(a, connect_character(&scope, 0xb1, 0)).await?;
    let probe = async {
        let target = tile(b.world_spatial().actor_position)?;
        let adjacent = |at: TilePos| {
            at != target
                && at.floor == target.floor
                && at.x.abs_diff(target.x).max(at.y.abs_diff(target.y)) <= 1
        };
        walk_to(a, b, world, adjacent).await?;
        walk_to(&mut c, b, world, adjacent).await?;
        let index = provisioning::item_index()?;
        let rope = provisioning::item_reference(&index, 3003)?;
        let item = |client: &DevClientSession| {
            client
                .inventory()
                .and_then(|inventory| {
                    inventory
                        .entries
                        .iter()
                        .find(|entry| entry.item_definition_ref == rope)
                })
                .map(|entry| entry.handle.get())
                .ok_or("no carried starter rope")
        };
        let actor = own_actor(b)?;
        trade_offer(a, actor, item(a)?, ResultCode::Offered).await?;
        let third_item = item(&c)?;
        let result = trade_offer(&mut c, actor, third_item, ResultCode::PartnerBusy).await;
        let cancel = async {
            let payload = wire::encode_intent(wire::Intent::Cancel)
                .map_err(|error| format!("cancel encode: {error:?}"))?;
            let reply = character_prep::command_unless_busy(
                a,
                wire::CAPABILITY_PLAYER_TRADE_V1,
                wire::COMMAND_TYPE_PLAYER_TRADE_INTENT,
                &payload,
            )
            .await?;
            if reply.status != CommandStatus::Accepted
                || wire::decode_result(&reply.payload).ok() != Some(ResultCode::Cancelled)
            {
                return Err(format!("trade cleanup refused: {reply:?}").into());
            }
            Ok(())
        }
        .await;
        result.and(cancel)
    }
    .await;
    let cleanup = logout(&mut c).await;
    probe.and(cleanup)
}

async fn guild_guest_room(
    owner: &mut DevClientSession,
    guest: &mut DevClientSession,
) -> TestResult {
    use oteryn_dev_client::client_ui::{chat as ui, chat_guild_guest as guest_ui};
    use oteryn_protocol_oteryn::{chat::guild_guest as guest_wire, guild, guild_bank as bank};

    const NAME: &str = "Qualification Guests";
    let payload = guild::encode_guild_intent(&guild::GuildIntent::Found { name: NAME.into() })
        .map_err(|error| format!("guild setup encode: {error:?}"))?;
    let reply = character_prep::command_unless_busy(
        owner,
        guild::CAPABILITY_GUILD_V1,
        guild::COMMAND_TYPE_GUILD_INTENT,
        &payload,
    )
    .await?;
    let founded = guild::decode_guild_intent_result(&reply.payload)
        .map_err(|error| format!("guild setup decode: {error:?}"))?;
    if reply.status != CommandStatus::Accepted || founded.code != 1 {
        return Err(format!("could not found the guest guild: {founded:?}").into());
    }

    let guild_id = founded.guild;
    let played = async {
        let invited = owner.session_mut().guild_guest_edit(&own_name(guest)?, true).await?;
        if invited.status != CommandStatus::Accepted || invited.disposition != ChatDisposition::Ok {
            return Err(format!("guild guest invitation refused: {invited:?}").into());
        }
        let payload = guest_wire::encode_rooms_query(None).map_err(|error| format!("guest-list encode: {error:?}"))?;
        let listed = character_prep::command_unless_busy(guest, guild::CAPABILITY_GUILD_V1,
            guild::COMMAND_TYPE_GUILD_QUERY, &payload).await?;
        if listed.status != CommandStatus::Accepted {
            return Err(format!("guest-list query refused: {:?}", listed.status).into());
        }
        let rooms = guest_wire::decode_rooms(&listed.payload)
            .map_err(|error| format!("guest-list decode: {error:?}"))?;
        if !rooms.iter().any(|room| room.guild == guild_id && room.name == NAME) {
            return Err(format!("guest guild missing from served rooms: {rooms:?}").into());
        }

        let mut panel = ui::ChatPanel::default();
        guest_ui::replace_rooms(&mut panel.console, rooms);
        let tab = ui::ChannelTab::GuildGuest(guild_id);
        ui::open_entry(&mut panel, &mut Default::default(), &mut Default::default(),
            &ui::ChannelEntry::Local(tab.clone()));
        if panel.console.current.as_ref() != Some(&tab) || panel.console.tab_label(&tab) != NAME {
            return Err("the invited guild's named guest tab did not open".into());
        }

        let speaker = own_name(owner)?;
        let text = "A07 welcome to guild chat";
        chat_expect(owner, ChatIntent::Guild { text: text.into() }, ChatDisposition::Ok).await?;
        let line = character_prep::await_state(guest, "guild line in guest chat", |client, _| {
            client.chat_log()?.lines().find(|line| matches!(line, ChatLine::Guild(line)
                if line.guild_id == guild_id && line.rank == 1 && line.speaker_name == speaker && line.text == text
            )).cloned()
        }).await?;
        panel.lines.push(line);
        if !ui::panel_text(&panel).contains(&format!("{speaker}: {text}")) {
            return Err("the guild's live line was missing from its open guest tab".into());
        }
        Ok(())
    }.await;
    let cleanup = async {
        let payload = bank::encode_guild_bank_intent(&bank::GuildBankIntent {
            guild: guild_id,
            action: bank::GuildBankAction::Disband(NAME.into()),
        })
        .map_err(|error| format!("disband encode: {error:?}"))?;
        let reply = character_prep::command_unless_busy(
            owner,
            bank::CAPABILITY_GUILD_BANK_V1,
            bank::COMMAND_TYPE_GUILD_BANK_INTENT,
            &payload,
        )
        .await?;
        if reply.status != CommandStatus::Accepted
            || !bank::decode_guild_bank_reply(&reply.payload).is_ok_and(|body| body.code == 1)
        {
            return Err(format!("disposable guest guild disband refused: {reply:?}").into());
        }
        Ok(())
    }
    .await;
    played.and(cleanup)
}
