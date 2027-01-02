use super::{
    TestDir, active_link, complete_automatic_capture, complete_automatic_capture_with, deliver_hit,
    read_status_poll, send_status_reply, start_scenario,
};
use bevy::{prelude::*, time::Real};
use oteryn_client_ui::party_skull::Intent;
use oteryn_session::test_support::wire::{analyser::*, party_skull::*};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
enum Order {
    HitFirst,
    StatusFirst,
    Interleaved,
}

struct Case {
    name: &'static str,
    hits: &'static [Option<u8>],
    situations: &'static [u8],
    legacy_captures: [(usize, usize); 3],
    placed_captures: usize,
}

type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

struct Replay {
    app: App,
    peer: tokio::io::DuplexStream,
    start: Instant,
    sequence: u64,
    identified: bool,
    placements: bool,
}

impl Replay {
    fn refresh_status(&self) -> TestResult<()> {
        active_link(&self.app)?.party_skull_request(Intent::PvpStatus);
        Ok(())
    }

    fn set_capture(&mut self, enabled: bool) {
        let mut owner = self
            .app
            .world_mut()
            .non_send_mut::<crate::bevy_shell::owner::HostOwner>();
        owner.open_graphics();
        owner.edit_preferences(|draft| draft.screenshots.on_player_attacking = enabled);
        owner.apply(true);
        assert_eq!(
            owner.settings.preferences.screenshots.on_player_attacking,
            enabled
        );
    }

    fn frame(&mut self, ms: u64) {
        self.app
            .world_mut()
            .resource_mut::<Time<Real>>()
            .update_with_instant(self.start + Duration::from_millis(ms));
        self.app.update();
    }

    async fn hits(&mut self, ms: u64, attackers: &[Option<u8>]) -> TestResult<()> {
        for &attacker in attackers {
            self.sequence += 1;
            deliver_hit(&self.app, &mut self.peer, self.sequence, attacker)
                .await
                .map_err(|error| format!("hit at {ms}ms for {attacker:?}: {error}"))?;
            // The analyser can coalesce an anonymous hit into an already delivered receipt.
            active_link(&self.app)?
                .set_pvp_hit_receipt_for_test(self.start + Duration::from_millis(ms));
        }
        Ok(())
    }

    async fn status(&mut self, sent_ms: u64, ms: u64, attackers: &[u8]) -> TestResult<()> {
        let situations = attackers
            .iter()
            .enumerate()
            .map(|(index, &marker)| PvpSituation {
                incoming: true,
                remaining_ms: 69000,
                situation_id: self.identified.then_some(index as u64 + 1),
                attacker_placement: self.placements.then_some([marker; 16]),
            })
            .collect();
        self.status_snapshot(sent_ms, ms, situations).await
    }

    async fn status_snapshot(
        &mut self,
        sent_ms: u64,
        ms: u64,
        situations: Vec<PvpSituation>,
    ) -> TestResult<()> {
        let command_id = read_status_poll(&mut self.peer).await?;
        if ms > sent_ms {
            // Drive a frame while the command is outstanding, immediately before the reply.
            self.frame(ms - 1);
        }
        self.sequence += 1;
        let status = PvpStatus {
            points_milli: [0; 3],
            red_limits_milli: [3000; 3],
            black_limits_milli: [6000; 3],
            skull: 0,
            remaining_ms: 0,
            situations,
        };
        send_status_reply(
            &self.app,
            &mut self.peer,
            self.sequence,
            command_id,
            &status,
        )
        .await
        .map_err(|error| format!("status at {ms}ms: {error}"))?;
        active_link(&self.app)?
            .set_pvp_status_receipt_for_test(self.start + Duration::from_millis(ms))
            .ok_or("PvP status receipt")?;
        Ok(())
    }

    async fn busy_status(&mut self) -> TestResult<()> {
        use oteryn_session::{test_support::wire, write_frame};

        let command_id = read_status_poll(&mut self.peer).await?;
        self.sequence += 1;
        write_frame(
            &mut self.peer,
            &wire::encode_command_result(
                1,
                self.sequence,
                command_id,
                wire::CommandStatus::Rejected,
                wire::COMMAND_BUSY_REFUSAL,
            )?,
        )
        .await?;
        let link = active_link(&self.app)?;
        while link.party_skull_panel().pending {
            tokio::task::yield_now().await;
        }
        assert!(link.party_skull_panel().status_received_at.is_none());
        Ok(())
    }

    fn finish_captures(&mut self, ms: u64) -> TestResult<()> {
        self.frame(ms);
        super::wait_for_writes(&mut self.app)?;
        while self
            .app
            .world_mut()
            .query::<&bevy::render::view::screenshot::Screenshot>()
            .iter(self.app.world())
            .next()
            .is_some()
        {
            complete_automatic_capture(&mut self.app)?;
        }
        Ok(())
    }

    fn readback_requested(&mut self) -> bool {
        self.app
            .world_mut()
            .query::<&bevy::render::view::screenshot::Screenshot>()
            .iter(self.app.world())
            .next()
            .is_some()
    }
}

async fn start_replay(
    attributed: bool,
    placements: bool,
) -> TestResult<(Replay, TestDir, tokio::task::JoinHandle<()>)> {
    let mut caps = vec![CAPABILITY_ANALYSER_V1, CAPABILITY_PARTY_SKULL_V1];
    if attributed {
        caps.extend([
            CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1,
            CAPABILITY_PVP_SITUATION_ID_V1,
        ]);
    }
    if placements {
        caps.push(CAPABILITY_PVP_SITUATION_ATTACKER_V1);
    }
    let (app, fixture, peer, runner) = start_scenario(&caps)
        .await
        .map_err(|error| format!("session setup: {error}"))?;
    let start = app
        .world()
        .resource::<Time<Real>>()
        .last_update()
        .ok_or("test clock")?;
    let replay = Replay {
        app,
        peer,
        start,
        sequence: 0,
        identified: attributed,
        placements,
    };
    Ok((replay, fixture, runner))
}

async fn replay(
    case: &Case,
    placements: bool,
    order: Order,
    hit_ms: u64,
    gap_ms: u64,
) -> TestResult<usize> {
    let attributed = placements || case.hits.iter().any(Option::is_some);
    let (mut replay, fixture, runner) = start_replay(attributed, placements).await?;
    replay.frame(0);
    replay.status(0, 0, &[]).await?;
    replay.frame(0);

    let first = 2000;
    let last = first + gap_ms;
    match order {
        Order::HitFirst => {
            replay.hits(hit_ms, case.hits).await?;
            replay.finish_captures(hit_ms)?;
            replay.frame(first);
            replay.status(first, last, case.situations).await?;
        }
        Order::StatusFirst => {
            replay.frame(first);
            replay.status(first, first, case.situations).await?;
            replay.finish_captures(first)?;
            replay.hits(last, case.hits).await?;
        }
        Order::Interleaved => {
            let (before, after) = case.hits.split_at(case.hits.len() / 2);
            replay.hits(first, before).await?;
            if !before.is_empty() {
                replay.finish_captures(first)?;
            } else {
                replay.frame(first);
            }
            replay.status(first, first, case.situations).await?;
            replay.hits(last, after).await?;
        }
    }
    replay.finish_captures(last)?;
    let count = std::fs::read_dir(fixture.path())?.count();
    drop(replay);
    runner.await?;
    Ok(count)
}

async fn replay_defensive_hit_then_paralysis(
    first_poll_busy: bool,
    hit_ms: u64,
    outgoing_remaining_ms: u64,
    remaining_ms: u64,
    reply_ms: u64,
) -> TestResult<usize> {
    let (mut replay, fixture, runner) = start_replay(true, true).await?;
    replay.frame(0);
    replay
        .status_snapshot(
            0,
            0,
            vec![PvpSituation {
                incoming: false,
                remaining_ms: outgoing_remaining_ms,
                situation_id: Some(2),
                attacker_placement: None,
            }],
        )
        .await?;
    replay.frame(0);
    if hit_ms < 2000 {
        replay.hits(hit_ms, &[Some(17)]).await?;
        replay.finish_captures(hit_ms)?;
        assert_eq!(std::fs::read_dir(fixture.path())?.count(), 1);
    }

    replay.frame(2000);
    if first_poll_busy {
        replay.busy_status().await?;
        replay.frame(2000);
    } else {
        replay.status(2000, 2100, &[]).await?;
        replay.frame(2100);
    }
    if hit_ms > 2000 {
        replay.hits(hit_ms, &[Some(17)]).await?;
        replay.finish_captures(hit_ms)?;
        assert_eq!(std::fs::read_dir(fixture.path())?.count(), 1);
    }
    replay.frame(4000);
    replay.busy_status().await?;
    replay.frame(4000);

    // The same attacker opens a new incoming situation with paralysis and no hit receipt.
    replay.frame(6000);
    replay
        .status_snapshot(
            6000,
            reply_ms,
            vec![PvpSituation {
                incoming: true,
                remaining_ms,
                situation_id: Some(1),
                attacker_placement: Some([17; 16]),
            }],
        )
        .await?;
    replay.finish_captures(reply_ms)?;
    let count = std::fs::read_dir(fixture.path())?.count();
    drop(replay);
    runner.await?;
    Ok(count)
}

async fn replay_offensive_hit_then_busy_retry(
    reply_ms: u64,
    remaining_ms: u64,
) -> TestResult<usize> {
    let (mut replay, fixture, runner) = start_replay(true, true).await?;
    replay.frame(0);
    replay.status(0, 0, &[]).await?;
    replay.frame(0);
    replay.hits(100, &[Some(17)]).await?;
    replay.finish_captures(100)?;
    assert_eq!(std::fs::read_dir(fixture.path())?.count(), 0);

    replay.frame(2000);
    replay.busy_status().await?;
    replay.finish_captures(2000)?;
    assert_eq!(std::fs::read_dir(fixture.path())?.count(), 0);
    replay.frame(4000);
    replay
        .status_snapshot(
            4000,
            reply_ms,
            vec![PvpSituation {
                incoming: true,
                // This is the same 70-second situation opened by the hit at 0.1s.
                remaining_ms,
                situation_id: Some(1),
                attacker_placement: Some([17; 16]),
            }],
        )
        .await?;
    replay.finish_captures(reply_ms)?;
    let count = std::fs::read_dir(fixture.path())?.count();
    drop(replay);
    runner.await?;
    Ok(count)
}

async fn replay_seen_situation_after_busy(sample_delay_ms: u64) -> TestResult<usize> {
    let (mut replay, fixture, runner) = start_replay(true, true).await?;
    let situation = |remaining_ms| PvpSituation {
        incoming: true,
        remaining_ms,
        situation_id: Some(1),
        attacker_placement: Some([17; 16]),
    };
    replay.frame(0);
    replay.status(0, 0, &[]).await?;
    replay.frame(0);
    replay.hits(100, &[Some(17)]).await?;
    replay.finish_captures(100)?;
    replay.frame(2000);
    replay
        .status_snapshot(2000, 2100, vec![situation(68100)])
        .await?;
    replay.finish_captures(2100)?;
    assert_eq!(std::fs::read_dir(fixture.path())?.count(), 1);

    replay.frame(4000);
    replay.busy_status().await?;
    replay.frame(4000);
    replay.frame(6000);
    let reply_ms = 6140 + sample_delay_ms;
    replay
        .status_snapshot(6000, reply_ms, vec![situation(64100 - sample_delay_ms)])
        .await?;
    replay.finish_captures(reply_ms)?;
    let count = std::fs::read_dir(fixture.path())?.count();
    drop(replay);
    runner.await?;
    Ok(count)
}

async fn replay_numbered_engagements(
    defensive: bool,
    busy_count: u64,
    sample_delay: u64,
    reply_delay: u64,
) -> TestResult<(usize, usize, bool)> {
    use super::super::super::tests::colored_frame;

    let (mut replay, fixture, runner) = start_replay(true, true).await?;
    let outgoing = |remaining_ms| PvpSituation {
        incoming: false,
        remaining_ms,
        situation_id: Some(2),
        attacker_placement: None,
    };
    replay.frame(0);
    replay
        .status_snapshot(0, 0, vec![outgoing(if defensive { 3910 } else { 70000 })])
        .await?;
    replay.finish_captures(0)?;
    let prior = std::fs::read_dir(fixture.path())?.count();
    let hit_ms = if defensive {
        replay.frame(2000);
        replay
            .status_snapshot(2000, 2000, vec![outgoing(1910)])
            .await?;
        replay.finish_captures(2000)?;
        3900
    } else {
        100
    };
    replay.hits(hit_ms, &[Some(17)]).await?;
    replay.frame(hit_ms);
    if replay.readback_requested() {
        complete_automatic_capture_with(&mut replay.app, colored_frame([100, 0, 0, 255]))?;
    }

    let mut sent = if defensive { 4000 } else { 2000 };
    for _ in 0..busy_count {
        replay.frame(sent);
        replay.busy_status().await?;
        replay.finish_captures(sent)?;
        sent += 2000;
    }
    replay.frame(sent);
    let sample = sent + sample_delay;
    let reply = sample + reply_delay;
    let start = if defensive { 3950 } else { 100 };
    let mut situations = vec![PvpSituation {
        incoming: true,
        remaining_ms: 70000 - (sample - start),
        situation_id: Some(1),
        attacker_placement: Some([17; 16]),
    }];
    if !defensive {
        situations.push(outgoing(70000 - sample));
    }
    replay.status_snapshot(sent, reply, situations).await?;
    replay.finish_captures(reply)?;
    let colors = file_colors(&fixture)?;
    drop(replay);
    runner.await?;
    Ok((prior, colors.len(), colors.contains(&[0, 0, 100])))
}

fn incoming_situation(id: u64, remaining_ms: u64) -> PvpSituation {
    PvpSituation {
        incoming: true,
        remaining_ms,
        situation_id: Some(id),
        attacker_placement: Some([17; 16]),
    }
}

fn run_regression<F>(
    scenario: impl FnOnce() -> F + Send + 'static,
) -> Result<(), crate::play::capture_test_support::Error>
where
    F: Future<Output = TestResult<()>>,
{
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(10), scenario())
                        .await?
                        .map_err(|error| error.to_string().into())
                })
        })?
        .join()
        .map_err(|_| "PvP screenshot regression panicked")?
}

#[test]
fn pvp_screenshot_delayed_defensive_hit_cannot_supply_paralysis_frame()
-> Result<(), crate::play::capture_test_support::Error> {
    use super::super::super::tests::colored_frame;

    run_regression(|| async {
        let (mut replay, fixture, runner) = start_replay(true, true).await?;
        replay.frame(0);
        replay.status(0, 0, &[]).await?;
        replay.frame(4000);

        // The defensive hit occurred at 3900ms but reached the client after the
        // same player opened a different, incoming situation at 3950ms.
        replay.hits(4100, &[Some(17)]).await?;
        replay.frame(4100);
        if replay.readback_requested() {
            complete_automatic_capture_with(&mut replay.app, colored_frame([100, 0, 0, 255]))?;
        }
        // Sampled at 4060ms and received at 4200ms.
        replay
            .status_snapshot(4000, 4200, vec![incoming_situation(1, 69890)])
            .await?;
        replay.finish_captures(4200)?;
        assert_eq!(
            file_colors(&fixture)?,
            [[60, 40, 20]],
            "the paralysis must use the fresh readback"
        );
        drop(replay);
        runner.await?;
        Ok(())
    })
}

#[test]
fn pvp_screenshot_keeps_first_manual_reply_after_enabling()
-> Result<(), crate::play::capture_test_support::Error> {
    run_regression(|| async {
        let (mut replay, fixture, runner) = start_replay(true, true).await?;
        replay.set_capture(false);
        replay.frame(0);
        replay.refresh_status()?;
        replay.set_capture(true);
        replay
            .status_snapshot(0, 0, vec![incoming_situation(9, 69000)])
            .await?;
        replay.refresh_status()?;
        replay
            .status_snapshot(0, 0, vec![incoming_situation(1, 69000)])
            .await?;

        replay.frame(0);
        let owner = replay
            .app
            .world()
            .non_send::<crate::bevy_shell::owner::HostOwner>();
        assert_eq!(
            owner
                .settings
                .pvp_situation_capture()
                .map(|capture| capture.id),
            Some(1)
        );
        replay.finish_captures(0)?;
        replay
            .status_snapshot(0, 0, vec![incoming_situation(2, 69000)])
            .await?;
        replay.finish_captures(0)?;
        assert_eq!(std::fs::read_dir(fixture.path())?.count(), 2);
        drop(replay);
        runner.await?;
        Ok(())
    })
}

async fn replay_manual_refresh_preserves_both_ids() -> TestResult<()> {
    let (mut replay, fixture, runner) = start_replay(true, true).await?;
    replay.frame(0);
    replay.status(0, 0, &[]).await?;
    replay.frame(2000);
    replay
        .status_snapshot(2000, 2000, vec![incoming_situation(1, 69000)])
        .await?;
    replay.refresh_status()?;
    replay
        .status_snapshot(2000, 2000, vec![incoming_situation(2, 69000)])
        .await?;
    replay.finish_captures(2000)?;
    let saved = std::fs::read_dir(fixture.path())?.count();
    drop(replay);
    runner.await?;
    if saved != 2 {
        return Err(format!("two reports before one frame: expected 2 files, got {saved}").into());
    }
    Ok(())
}

async fn replay_enable_requires_fresh_status() -> TestResult<()> {
    let (mut replay, fixture, runner) = start_replay(true, true).await?;
    replay.set_capture(false);
    replay.frame(0);
    replay.refresh_status()?;
    replay
        .status_snapshot(0, 0, vec![incoming_situation(1, 100)])
        .await?;
    replay.frame(2000);
    replay.refresh_status()?;
    replay.set_capture(true);
    replay.finish_captures(2000)?;
    let before_reply = std::fs::read_dir(fixture.path())?.count();
    replay
        .status_snapshot(2000, 2000, vec![incoming_situation(2, 100)])
        .await?;
    replay.finish_captures(2100)?;
    let before_fresh = std::fs::read_dir(fixture.path())?.count();
    replay
        .status_snapshot(2100, 2100, vec![incoming_situation(3, 69000)])
        .await?;
    replay.finish_captures(2100)?;
    let final_count = std::fs::read_dir(fixture.path())?.count();
    drop(replay);
    runner.await?;
    if (before_reply, before_fresh, final_count) != (0, 0, 1) {
        return Err(format!(
            "enable boundary: expected (0, 0, 1) files, got ({before_reply}, {before_fresh}, {final_count})"
        ).into());
    }
    Ok(())
}

async fn replay_situations_get_distinct_fresh_frames() -> TestResult<()> {
    use super::super::super::tests::colored_frame;

    let (mut replay, fixture, runner) = start_replay(true, true).await?;
    replay.frame(0);
    replay.status(0, 0, &[]).await?;
    replay.frame(0);
    replay.hits(1900, &[Some(17)]).await?;
    replay.frame(1900);
    assert!(
        !replay.readback_requested(),
        "an unbound hit must not request a readback"
    );
    assert_eq!(std::fs::read_dir(fixture.path())?.count(), 0);

    replay.frame(2000);
    replay
        .status_snapshot(2000, 2100, vec![incoming_situation(1, 69800)])
        .await?;
    replay.frame(2100);
    complete_automatic_capture_with(&mut replay.app, colored_frame([100, 0, 0, 255]))?;

    // The repeated ID must not consume a new readback.
    replay.refresh_status()?;
    replay
        .status_snapshot(
            2100,
            2100,
            vec![incoming_situation(1, 69800), incoming_situation(2, 69800)],
        )
        .await?;
    replay.frame(2100);
    complete_automatic_capture_with(&mut replay.app, colored_frame([0, 0, 100, 255]))
        .map_err(|error| format!("the second ID must request a fresh image: {error}"))?;

    assert_eq!(file_colors(&fixture)?, [[0, 0, 100], [100, 0, 0]]);
    drop(replay);
    runner.await?;
    Ok(())
}

fn file_colors(fixture: &TestDir) -> TestResult<Vec<[u8; 3]>> {
    let mut colors = Vec::new();
    for file in std::fs::read_dir(fixture.path())? {
        let (_, _, rgb) = crate::play::screenshot::saved_pixels(&std::fs::read(file?.path())?)?;
        colors.push([rgb[2], rgb[1], rgb[0]]);
    }
    colors.sort();
    Ok(colors)
}

#[test]
fn pvp_screenshot_pairing_matrix() -> Result<(), crate::play::capture_test_support::Error> {
    let cases = [
        Case {
            name: "one attributed",
            hits: &[Some(17)],
            situations: &[17],
            legacy_captures: [(1, 2); 3],
            placed_captures: 1,
        },
        Case {
            name: "two attributed",
            hits: &[Some(17), Some(18)],
            situations: &[17, 18],
            legacy_captures: [(4, 4); 3],
            placed_captures: 2,
        },
        Case {
            name: "defensive hit and unrelated paralysis",
            hits: &[Some(17)],
            situations: &[18],
            legacy_captures: [(1, 2); 3],
            placed_captures: 1,
        },
        Case {
            name: "one anonymous",
            hits: &[None],
            situations: &[17],
            legacy_captures: [(1, 2); 3],
            // Only the reported situation saves.
            placed_captures: 1,
        },
        Case {
            name: "anonymous defensive hit and unrelated paralysis",
            hits: &[None],
            situations: &[18],
            legacy_captures: [(1, 2); 3],
            placed_captures: 1,
        },
        Case {
            name: "two anonymous",
            hits: &[None, None],
            situations: &[17, 18],
            legacy_captures: [(2, 3), (2, 3), (2, 2)],
            placed_captures: 2,
        },
    ];
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let mut failures = Vec::new();
                    for case in &cases {
                        for (order, (near, far)) in
                            [Order::HitFirst, Order::StatusFirst, Order::Interleaved]
                                .into_iter()
                                .zip(case.legacy_captures)
                        {
                            for gap_ms in [0, 2000, 3000, 4000, 6000, 10000] {
                                let legacy = if gap_ms <= 2000 { near } else { far };
                                for (placements, expected) in
                                    [(false, legacy), (true, case.placed_captures)]
                                {
                                    check(
                                        &mut failures,
                                        case,
                                        placements,
                                        order,
                                        2000,
                                        gap_ms,
                                        expected,
                                    )
                                    .await?;
                                }
                            }
                        }
                    }
                    // The hit precedes the 2s poll. Delay its real reply across the
                    // old 4s cutoff, and all the way to 10s after the command was sent.
                    for case in &cases[..3] {
                        for gap_ms in [2000, 2200, 10000] {
                            check(
                                &mut failures,
                                case,
                                true,
                                Order::HitFirst,
                                100,
                                gap_ms,
                                case.placed_captures,
                            )
                            .await?;
                        }
                    }
                    for (name, first_poll_busy, hit_ms, outgoing_ms, remaining_ms, reply_ms) in [
                        ("two busy polls", true, 100, 200, 69000, 6100),
                        ("accepted empty control", false, 100, 200, 69000, 6100),
                        ("paralysis between busy polls", true, 100, 200, 66900, 6100),
                        (
                            "defensive hit and fresh paralysis between busy polls",
                            true,
                            2100,
                            2300,
                            66500,
                            6100,
                        ),
                        (
                            "fresh paralysis sampled at 6.060s",
                            true,
                            3900,
                            3910,
                            67890,
                            6200,
                        ),
                        (
                            "fresh paralysis sampled at 6.000s",
                            true,
                            3900,
                            3910,
                            67950,
                            6200,
                        ),
                    ] {
                        let count = tokio::time::timeout(
                            Duration::from_secs(10),
                            replay_defensive_hit_then_paralysis(
                                first_poll_busy,
                                hit_ms,
                                outgoing_ms,
                                remaining_ms,
                                reply_ms,
                            ),
                        )
                        .await?
                        .map_err(|error| format!("{name}: {error}"))?;
                        if count != 2 {
                            failures.push(format!("{name}: expected 2, got {count}"));
                        }
                    }
                    for (name, reply_ms, remaining_ms) in [
                        ("offensive hit before busy retry", 4100, 66000),
                        ("offensive hit before late busy retry", 6100, 66100),
                    ] {
                        let count = tokio::time::timeout(
                            Duration::from_secs(10),
                            replay_offensive_hit_then_busy_retry(reply_ms, remaining_ms),
                        )
                        .await?
                        .map_err(|error| format!("{name}: {error}"))?;
                        if count != 1 {
                            failures.push(format!("{name}: expected 1, got {count}"));
                        }
                    }
                    for sample_delay_ms in [0, 60, 200, 2100] {
                        let name =
                            format!("same situation ID after {sample_delay_ms}ms sample delay");
                        let count = tokio::time::timeout(
                            Duration::from_secs(10),
                            replay_seen_situation_after_busy(sample_delay_ms),
                        )
                        .await?
                        .map_err(|error| format!("{name}: {error}"))?;
                        if count != 1 {
                            failures.push(format!("{name}: expected 1, got {count}"));
                        }
                    }
                    for (name, defensive, retries) in [("P1a", true, 0), ("P1b", false, 1)] {
                        let (prior, total, used_hit_frame) = tokio::time::timeout(
                            Duration::from_secs(10),
                            replay_numbered_engagements(defensive, retries, 60, 140),
                        ).await?.map_err(|error| format!("{name}: {error}"))?;
                        let (expected, actual) = if defensive { (2, total) } else { (1, total - prior) };
                        if expected != actual {
                            failures.push(format!("{name}: expected {expected}, got {actual}"));
                        }
                        if defensive && used_hit_frame {
                            failures.push("P1a: the paralysis reused the defensive hit image".into());
                        }
                    }
                    for defensive in [false, true] {
                        for retries in [0, 1, 2] {
                            for sample in [0, 60, 200, 2100] {
                                for reply in [0, 60, 200, 2100] {
                                    let name = format!(
                                        "defensive={defensive}, retries={retries}, sample={sample}, reply={reply}"
                                    );
                                    let (prior, total, used_hit_frame) = tokio::time::timeout(
                                        Duration::from_secs(10),
                                        replay_numbered_engagements(defensive, retries, sample, reply),
                                    ).await?.map_err(|error| format!("{name}: {error}"))?;
                                    if (prior, total) != (1, 2) {
                                        failures.push(format!("{name}: expected (1, 2), got ({prior}, {total})"));
                                    }
                                    if used_hit_frame {
                                        failures.push(format!("{name}: used an unbound hit frame"));
                                    }
                                }
                            }
                        }
                    }
                    for (name, result) in [
                        ("manual refresh", tokio::time::timeout(Duration::from_secs(10), replay_manual_refresh_preserves_both_ids()).await),
                        ("enable boundary", tokio::time::timeout(Duration::from_secs(10), replay_enable_requires_fresh_status()).await),
                        ("fresh situation frames", tokio::time::timeout(Duration::from_secs(10), replay_situations_get_distinct_fresh_frames()).await),
                    ] {
                        match result {
                            Ok(Ok(())) => {}
                            Ok(Err(error)) => failures.push(format!("{name}: {error}")),
                            Err(error) => failures.push(format!("{name}: {error}")),
                        }
                    }
                    assert!(failures.is_empty(), "{}", failures.join("\n"));
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "PvP screenshot matrix panicked")?
}

async fn check(
    failures: &mut Vec<String>,
    case: &Case,
    placements: bool,
    order: Order,
    hit_ms: u64,
    gap_ms: u64,
    expected: usize,
) -> Result<(), crate::play::capture_test_support::Error> {
    let context = format!(
        "{} with placements={placements}, {order:?}, hit={hit_ms}ms, gap={gap_ms}ms",
        case.name
    );
    let count = tokio::time::timeout(
        Duration::from_secs(10),
        replay(case, placements, order, hit_ms, gap_ms),
    )
    .await?
    .map_err(|error| format!("{context}: {error}"))?;
    if count != expected {
        failures.push(format!("{context}: expected {expected}, got {count}"));
    }
    Ok(())
}
