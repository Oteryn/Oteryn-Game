use super::{
    TestDir, active_link, complete_automatic_capture, deliver_hit, read_status_poll,
    send_status_reply, start_scenario,
};
use bevy::{prelude::*, time::Real};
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

    async fn busy_status(&mut self, ms: u64) -> TestResult<()> {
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
        link.set_failed_pvp_status_receipt_for_test(self.start + Duration::from_millis(ms))
            .ok_or("busy PvP status receipt")?;
        Ok(())
    }

    fn finish_captures(&mut self, ms: u64) -> TestResult<()> {
        self.frame(ms);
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
        replay.busy_status(2000).await?;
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
    replay.busy_status(4000).await?;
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
    assert_eq!(std::fs::read_dir(fixture.path())?.count(), 1);

    replay.frame(2000);
    replay.busy_status(2000).await?;
    replay.finish_captures(2000)?;
    assert_eq!(std::fs::read_dir(fixture.path())?.count(), 1);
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
    replay.busy_status(4000).await?;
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
            placed_captures: 2,
        },
        Case {
            name: "one anonymous",
            hits: &[None],
            situations: &[17],
            legacy_captures: [(1, 2); 3],
            // With 674 the situation carries an identity even when the hit does not.
            placed_captures: 2,
        },
        Case {
            name: "anonymous defensive hit and unrelated paralysis",
            hits: &[None],
            situations: &[18],
            legacy_captures: [(1, 2); 3],
            placed_captures: 2,
        },
        Case {
            name: "two anonymous",
            hits: &[None, None],
            situations: &[17, 18],
            legacy_captures: [(2, 3), (2, 3), (2, 2)],
            // The two hits coalesce into one anonymous receipt upstream.
            placed_captures: 3,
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
