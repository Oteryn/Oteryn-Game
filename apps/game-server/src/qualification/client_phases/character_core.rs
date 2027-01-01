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
const CORE_SLICES: [&str; 6] = [
    "M01.turn-result",
    "S18.say-echo",
    "S18.whisper-echo",
    "W15a.list-relogin",
    "M01.step-relogin",
    "M01.diagonal-step",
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
            .settled_reply(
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
            ChatSpeechMode::Yell | ChatSpeechMode::MonsterSay | ChatSpeechMode::MonsterYell => {
                unreachable!()
            }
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

    slices.running = Some("M01.diagonal-step");
    let started = std::time::Instant::now();
    let result = diagonal_steps(&mut client, world).await;
    let seconds = started.elapsed().as_secs_f64();
    // Nothing after this slice needs a diagonal step, so its failure does not end the journey.
    evidence(&match result {
        Ok(()) => slices.pass("M01.diagonal-step", seconds),
        Err(error) => {
            evidence(&format!("M01_DIAGONAL_GAP error={error}"));
            slices.fail(
                "M01.diagonal-step",
                &verdict::classify(error.as_ref()),
                seconds,
            )
        }
    });
    let here = tile(client.world_spatial().actor_position)?;
    let back = route(world, here, |at| at == TOWN).ok_or("diagonal return route")?;
    walk(&mut client, world, &back).await?;
    Ok(client)
}

/// Every diagonal with the two cardinal steps that reach the same tile.
const DIAGONALS: [(StepDirection, [StepDirection; 2]); 4] = [
    (
        StepDirection::NorthEast,
        [StepDirection::North, StepDirection::East],
    ),
    (
        StepDirection::SouthEast,
        [StepDirection::South, StepDirection::East],
    ),
    (
        StepDirection::SouthWest,
        [StepDirection::South, StepDirection::West],
    ),
    (
        StepDirection::NorthWest,
        [StepDirection::North, StepDirection::West],
    ),
];

fn neighbour(at: TilePos, direction: StepDirection) -> Option<TilePos> {
    let (dx, dy) = match direction {
        StepDirection::North => (0, -1),
        StepDirection::East => (1, 0),
        StepDirection::South => (0, 1),
        StepDirection::West => (-1, 0),
        StepDirection::NorthEast => (1, -1),
        StepDirection::SouthEast => (1, 1),
        StepDirection::SouthWest => (-1, 1),
        StepDirection::NorthWest => (-1, -1),
    };
    Some(TilePos {
        x: at.x.checked_add_signed(dx)?,
        y: at.y.checked_add_signed(dy)?,
        floor: at.floor,
    })
}

fn opposite(direction: StepDirection) -> StepDirection {
    match direction {
        StepDirection::North => StepDirection::South,
        StepDirection::East => StepDirection::West,
        StepDirection::South => StepDirection::North,
        StepDirection::West => StepDirection::East,
        StepDirection::NorthEast => StepDirection::SouthWest,
        StepDirection::SouthEast => StepDirection::NorthWest,
        StepDirection::SouthWest => StepDirection::NorthEast,
        StepDirection::NorthWest => StepDirection::SouthEast,
    }
}

/// The next tile, when the step lands there and not on another floor or a teleport target.
fn plain_step(world: &BundleWorld, at: TilePos, direction: StepDirection) -> Option<TilePos> {
    neighbour(at, direction).filter(|next| destination(world, at, direction) == Some(*next))
}

fn wall(world: &BundleWorld, at: TilePos, direction: StepDirection) -> bool {
    destination(world, at, direction).is_none()
        && neighbour(at, direction).is_some_and(|next| {
            world.qualification_step_ground(next) == crate::map::floor::Ground::Blocked
        })
}

/// One step to the adjacent tile. The server's forecast for this direction, its receipt and the
/// motion it publishes must name the same duration. A creature on
/// the tile is waited for, as in `walk`. Returns the committed duration.
async fn checked_step(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    direction: StepDirection,
) -> TestResult<u32> {
    let from = tile(client.world_spatial().actor_position)?;
    let expected = plain_step(world, from, direction).ok_or("planned step has no plain landing")?;
    let motion = |client: &oteryn_dev_client::DevClientSession| {
        let entities = client.world_entities()?;
        entities
            .iter()
            .find(|entry| &entry.entity.identity == entities.own_identity())?
            .motion
    };
    let occupied_until = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let forecast = motion(client)
            .ok_or("own motion forecast missing")?
            .prewalk_ms[usize::from(direction as u8 - 1)];
        // The server gives no forecast while something stands on the tile. It can walk off
        // before the step, so the step waits for the forecast it is compared with.
        if forecast == 0 && tokio::time::Instant::now() < occupied_until {
            client.service_liveness(Duration::from_millis(100)).await?;
            continue;
        }
        let step = client.step_retrying(direction).await?;
        // The tile is open ground. A creature blocks it for a while and can be gone from this
        // view, or not yet in it, when the reply arrives; a tile that stays blocked still fails.
        let actual = tile(client.world_spatial().actor_position)?;
        if step.disposition == StepDisposition::Blocked
            && actual == from
            && tokio::time::Instant::now() < occupied_until
        {
            client.service_liveness(Duration::from_millis(500)).await?;
            continue;
        }
        let published = motion(client)
            .ok_or("own step motion missing")?
            .step_duration_ms;
        if step.disposition != StepDisposition::Moved
            || step.world_spatial_delta.is_none()
            || actual != expected
            || forecast == 0
            || step.step_wait_ms != forecast
            || published != forecast
        {
            return Err(format!(
                "step {direction:?} from={from:?} expected={expected:?} actual={actual:?} \
                 forecast={forecast} published={published} reply={step:?}"
            )
            .into());
        }
        client
            .service_liveness(Duration::from_millis(u64::from(step.step_wait_ms)))
            .await?;
        return Ok(step.step_wait_ms);
    }
}

/// Diagonal movement of a real session: all four directions move both axes and take three times
/// as long as a cardinal step onto the same tile; a wall refuses the step and changes nothing;
/// one blocked side tile does not stop it, because only the destination is tested
/// (`crates/gameplay/world/src/movement/m40_diagonal_tests.rs`).
async fn diagonal_steps(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
) -> TestResult {
    let here = tile(client.world_spatial().actor_position)?;
    let open = |at: TilePos| {
        DIAGONALS.iter().all(|(diagonal, [side, last])| {
            plain_step(world, at, *diagonal).is_some_and(|corner| {
                plain_step(world, corner, opposite(*diagonal)) == Some(at)
                    && plain_step(world, at, *side)
                        .and_then(|beside| plain_step(world, beside, *last))
                        == Some(corner)
            })
        })
    };
    let path = route(world, here, open).ok_or("no open square for diagonal steps in town")?;
    walk(client, world, &path).await?;
    for (diagonal, [side, last]) in DIAGONALS {
        let slow = checked_step(client, world, diagonal).await?;
        checked_step(client, world, opposite(diagonal)).await?;
        checked_step(client, world, side).await?;
        let fast = checked_step(client, world, last).await?;
        if Some(slow) != fast.checked_mul(3) {
            return Err(format!(
                "{diagonal:?} took {slow} ms, a cardinal step onto the same tile {fast} ms"
            )
            .into());
        }
        checked_step(client, world, opposite(diagonal)).await?;
        evidence(&format!(
            "M01_DIAGONAL direction={diagonal:?} step_ms={slow} cardinal_ms={fast}"
        ));
    }

    let walled = |at: TilePos| {
        DIAGONALS
            .into_iter()
            .map(|(diagonal, _)| diagonal)
            .find(|diagonal| wall(world, at, *diagonal))
    };
    let here = tile(client.world_spatial().actor_position)?;
    let path = route(world, here, |at| walled(at).is_some()).ok_or("no diagonal wall in town")?;
    walk(client, world, &path).await?;
    let before = client.world_spatial().actor_position;
    let direction = walled(tile(before)?).ok_or("diagonal wall absent after the walk")?;
    let step = client.step_retrying(direction).await?;
    if step.disposition != StepDisposition::Blocked
        || step.world_spatial_delta.is_some()
        || step.step_wait_ms != 0
        || client.world_spatial().actor_position != before
    {
        return Err(format!("wall {direction:?} of {before:?} did not block: {step:?}").into());
    }
    evidence(&format!(
        "M01_DIAGONAL wall={direction:?} at={before:?} disposition=Blocked"
    ));

    let cut = |at: TilePos| {
        DIAGONALS
            .into_iter()
            .find(|(diagonal, sides)| {
                plain_step(world, at, *diagonal).is_some()
                    && sides.iter().any(|side| wall(world, at, *side))
            })
            .map(|(diagonal, _)| diagonal)
    };
    let here = tile(before)?;
    let path = route(world, here, |at| cut(at).is_some()).ok_or("no passable corner in town")?;
    walk(client, world, &path).await?;
    let at = tile(client.world_spatial().actor_position)?;
    let direction = cut(at).ok_or("passable corner absent after the walk")?;
    checked_step(client, world, direction).await?;
    evidence(&format!(
        "M01_DIAGONAL corner={direction:?} at={at:?} disposition=Moved"
    ));
    Ok(())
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
            blocked("M01.diagonal-step"),
        ]
    );
    assert!(
        slices
            .unfinished(&std::io::Error::other("again"), 0.0)
            .is_empty()
    );
}
