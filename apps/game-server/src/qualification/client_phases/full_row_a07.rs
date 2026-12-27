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
        match tokio::time::timeout(Duration::from_secs(24), action).await {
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
    if steps.0.is_empty() {
        Ok(())
    } else {
        Err(steps.0.join("|").into())
    }
}

fn own_name(client: &DevClientSession) -> TestResult<String> {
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
        "tells require level 3 and both accounts need to be above the private-channel speech gate",
    );
    character_prep::prepare_build(clients, 0, 100, "knight").await?;
    character_prep::prepare_build(clients, 1, 100, "knight").await?;

    let supported = world_join_capabilities(&[CAPABILITY_CHAT_PRIVATE_ECHO_V1], &[]);
    let mut a = connect_character_with_capabilities(clients, 0xa7, 0, &supported).await?;
    let outcome = async {
        let mut b = full_e2ef4::keep_alive(&mut a, connect_character(clients, 0xa8, 1)).await?;
        let probes = private_steps(&mut a, &mut b, steps).await;
        steps.check("logout-private-peer", logout(&mut b)).await;
        probes
    }
    .await;
    steps.check("logout-private-owner", logout(&mut a)).await;
    outcome
}

async fn private_steps(
    a: &mut DevClientSession,
    b: &mut DevClientSession,
    steps: &mut Steps,
) -> TestResult {
    use ChatDisposition::{NotInvited, NotOnline, Ok as Accepted, RoomNotOpen};
    let sender = own_name(a)?;
    let recipient = own_name(b)?;

    steps
        .check("tell-sender-echo", async {
            let text = "A07 addressed tell";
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
