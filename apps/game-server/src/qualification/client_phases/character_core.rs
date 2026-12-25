// Included in the World journey so route planning and admission keep their existing owners.
// These are bounded scenarios, not claims of complete coverage of M01 or S18.
const CORE_QUEST: &str = "oteryn:quest.a_father_s_burden_quest";

async fn character_core(
    client: oteryn_dev_client::DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    started_quest: Option<u32>,
) -> TestResult<oteryn_dev_client::DevClientSession> {
    let started = std::time::Instant::now();
    let mut slices = CoreSlices::default();
    let result = core_slices(client, clients, world, started_quest, &mut slices).await;
    if let Err(error) = &result {
        for line in slices.unfinished(error.as_ref(), started.elapsed().as_secs_f64()) {
            evidence(&line);
        }
    }
    result
}

/// The bounded slices of the core journey, in the order their verdicts are due.
const CORE_SLICES: [&str; 5] = [
    "M01.turn-result",
    "S18.say-echo",
    "S18.whisper-echo",
    "W15a.list-relogin",
    "M01.step-relogin",
];

/// Which slices already printed their one verdict, and which one is running.
#[derive(Default)]
struct CoreSlices {
    reported: Vec<&'static str>,
    running: Option<&'static str>,
}

impl CoreSlices {
    fn pass(&mut self, slice: &'static str, seconds: f64) -> String {
        self.reported.push(slice);
        format!("e2e_all scenario={slice} status=PASS seconds={seconds:.3}")
    }

    fn fail(&mut self, slice: &'static str, cause: &verdict::Cause, seconds: f64) -> String {
        self.reported.push(slice);
        let root = Self::root(slice, cause);
        format!(
            "e2e_all scenario={slice} status=FAIL seconds={seconds:.3}{}",
            cause.suffix(&root)
        )
    }

    fn root(slice: &str, cause: &verdict::Cause) -> String {
        match cause {
            verdict::Cause::Precondition { name } => format!("{slice}/{name}"),
            verdict::Cause::BlockedBy { root } => root.clone(),
            _ => format!("{slice}/journey"),
        }
    }

    /// One FAIL per slice without a verdict: the running slice carries the error's own cause and
    /// the ones behind it are blocked by it.
    fn unfinished(
        &mut self,
        error: &(dyn std::error::Error + 'static),
        seconds: f64,
    ) -> Vec<String> {
        let mut open: Vec<_> = CORE_SLICES
            .into_iter()
            .filter(|slice| !self.reported.contains(slice))
            .collect();
        open.sort_by_key(|slice| Some(*slice) != self.running);
        let Some(first) = open.first().copied() else {
            return Vec::new();
        };
        let cause = verdict::classify(error);
        let mut lines = vec![self.fail(first, &cause, seconds)];
        let blocked = verdict::Cause::BlockedBy {
            root: Self::root(first, &cause),
        };
        for slice in open.into_iter().skip(1) {
            lines.push(self.fail(slice, &blocked, 0.0));
        }
        lines
    }
}

async fn core_slices(
    mut client: oteryn_dev_client::DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    started_quest: Option<u32>,
    slices: &mut CoreSlices,
) -> TestResult<oteryn_dev_client::DevClientSession> {
    use oteryn_dev_client::{ChatDisposition, ChatIntent, ChatLine, ChatSpeechMode};
    use oteryn_protocol_oteryn::target_move;

    slices.running = Some("W15a.list-relogin");
    let journal_started = std::time::Instant::now();
    let journal = query_quest_journal(&mut client, &mut None, true).await?;
    let journal_seconds = journal_started.elapsed().as_secs_f64();
    slices.running = Some("M01.turn-result");
    let started = std::time::Instant::now();
    let initial = client.world_spatial().actor_position;
    let old_session = client.join_snapshot().game_session_id;
    for direction in [
        StepDirection::North,
        StepDirection::East,
        StepDirection::South,
        StepDirection::West,
    ] {
        // TARGET_MOVE has no exported encoder; its Turn branch embeds the STEP codec.
        let mut payload = Vec::new();
        bytes_field(&mut payload, 3, &encode_step_intent(direction));
        let result = client
            .session_mut()
            .gated_command(
                target_move::CAPABILITY_TARGET_MOVE_V1,
                target_move::COMMAND_TYPE_TARGET_MOVE_INTENT,
                &payload,
            )
            .await?;
        if result.status != CommandStatus::Accepted || result.payload != [8, 1] {
            return Err(format!("core turn {direction:?}: {result:?}").into());
        }
        if client.world_spatial().actor_position != initial {
            return Err("turn moved the player".into());
        }
    }
    evidence(&slices.pass("M01.turn-result", started.elapsed().as_secs_f64()));

    for (mode, text) in [
        (ChatSpeechMode::Say, "E2E ALL say"),
        (ChatSpeechMode::Whisper, "E2E ALL whisper"),
    ] {
        let scenario = match mode {
            ChatSpeechMode::Say => "S18.say-echo",
            ChatSpeechMode::Whisper => "S18.whisper-echo",
            ChatSpeechMode::Yell | ChatSpeechMode::MonsterSay => unreachable!(),
        };
        slices.running = Some(scenario);
        let started = std::time::Instant::now();
        let outcome = client
            .chat(&ChatIntent::Say {
                mode,
                text: text.into(),
            })
            .await?;
        if outcome.status != CommandStatus::Accepted || outcome.disposition != ChatDisposition::Ok {
            return Err(format!("core speech {mode:?}: {outcome:?}").into());
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            if client.chat_log().is_some_and(|log| {
                log.lines().any(|line| {
                    matches!(line,
                        ChatLine::Local { mode: seen_mode, text: seen_text, position, .. }
                        if *seen_mode == mode && seen_text == text && *position == initial
                    )
                })
            }) {
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(format!("core speech {mode:?} missing from client chat model").into());
            }
            client.service_liveness(Duration::from_millis(50)).await?;
            client.take_events();
        }
        evidence(&slices.pass(scenario, started.elapsed().as_secs_f64()));
    }

    slices.running = Some("M01.step-relogin");
    let started = std::time::Instant::now();
    // Move away from the configured spawn: a relogin that silently resets to spawn must fail.
    let direction = [
        StepDirection::North,
        StepDirection::East,
        StepDirection::South,
        StepDirection::West,
    ]
    .into_iter()
    .find(|direction| destination(world, TOWN, *direction).is_some_and(|at| at != TOWN))
    .ok_or("core has no legal step away from temple")?;
    walk(&mut client, world, &[direction]).await?;
    let saved = client.world_spatial().actor_position;
    if saved == initial {
        return Err("core step did not leave the configured spawn".into());
    }
    let (result, logout, attempts, busy_timed_out) =
        fixture_logout_retrying_busy(&mut client).await?;
    if busy_timed_out {
        return Err(format!(
            "core logout refused after Busy retries: {logout}; attempt count: {attempts}"
        )
        .into());
    }
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("core logout refused: {logout}").into());
    }
    drop(client);
    client = connect_world(clients, 0x76).await?;
    if client.join_snapshot().game_session_id == old_session
        || client.world_spatial().actor_position != saved
    {
        return Err("core fresh admission did not load the saved non-spawn position".into());
    }
    evidence(&slices.pass("M01.step-relogin", started.elapsed().as_secs_f64()));
    slices.running = Some("W15a.list-relogin");
    let journal_started = std::time::Instant::now();
    if query_quest_journal(&mut client, &mut None, false).await? != journal {
        return Err(
            "quest journal list changed across fresh admission without a quest action".into(),
        );
    }
    let seconds = journal_seconds + journal_started.elapsed().as_secs_f64();
    // Equal lists prove persistence only when the quest stored for this character is in them.
    let listed = started_quest.is_some_and(|index| {
        journal
            .iter()
            .any(|entry| entry.quest_index == index && !entry.completed)
    });
    evidence(&if listed {
        slices.pass("W15a.list-relogin", seconds)
    } else {
        evidence(&format!(
            "W15A_LIST seeded={started_quest:?} listed={journal:?}"
        ));
        let cause = match started_quest {
            Some(_) => verdict::Cause::Assertion,
            None => verdict::Cause::Precondition {
                name: "started-quest".into(),
            },
        };
        slices.fail("W15a.list-relogin", &cause, seconds)
    });
    let back = route(world, tile(saved)?, |at| at == TOWN).ok_or("core return route")?;
    walk(&mut client, world, &back).await?;
    Ok(client)
}

#[test]
fn a_failed_core_journey_reports_every_slice_without_a_verdict() {
    let mut slices = CoreSlices::default();
    slices.pass("M01.turn-result", 0.5);
    slices.running = Some("S18.whisper-echo");
    let lines = slices.unfinished(&std::io::Error::other("refused"), 2.0);
    let blocked = |slice: &str| {
        format!(
            "e2e_all scenario={slice} status=FAIL seconds=0.000 cause=blocked-by \
             root=S18.whisper-echo/journey"
        )
    };
    assert_eq!(
        lines,
        [
            "e2e_all scenario=S18.whisper-echo status=FAIL seconds=2.000 cause=transport \
             root=S18.whisper-echo/journey"
                .to_owned(),
            blocked("S18.say-echo"),
            blocked("W15a.list-relogin"),
            blocked("M01.step-relogin"),
        ]
    );
    assert!(
        slices
            .unfinished(&std::io::Error::other("again"), 0.0)
            .is_empty()
    );
}
