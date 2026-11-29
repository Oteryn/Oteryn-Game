use super::{active_link, complete_automatic_capture, deliver_hit, reply_status, start_scenario};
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
    legacy_captures: usize,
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
    fn frame(&mut self, seconds: u64) {
        self.app
            .world_mut()
            .resource_mut::<Time<Real>>()
            .update_with_instant(self.start + Duration::from_secs(seconds));
        self.app.update();
    }

    async fn hits(&mut self, seconds: u64, attackers: &[Option<u8>]) -> TestResult<()> {
        for &attacker in attackers {
            self.sequence += 1;
            deliver_hit(&self.app, &mut self.peer, self.sequence, attacker)
                .await
                .map_err(|error| format!("hit at {seconds}s for {attacker:?}: {error}"))?;
            // The analyser can coalesce an anonymous hit into an already delivered receipt.
            active_link(&self.app)?
                .set_pvp_hit_receipt_for_test(self.start + Duration::from_secs(seconds));
        }
        Ok(())
    }

    async fn status(&mut self, seconds: u64, attackers: &[u8]) -> TestResult<()> {
        self.sequence += 1;
        let status = PvpStatus {
            points_milli: [0; 3],
            red_limits_milli: [3000; 3],
            black_limits_milli: [6000; 3],
            skull: 0,
            remaining_ms: 0,
            situations: attackers
                .iter()
                .enumerate()
                .map(|(index, &marker)| PvpSituation {
                    incoming: true,
                    remaining_ms: 69000,
                    situation_id: self.identified.then_some(index as u64 + 1),
                    attacker_placement: self.placements.then_some([marker; 16]),
                })
                .collect(),
        };
        reply_status(&self.app, &mut self.peer, self.sequence, &status)
            .await
            .map_err(|error| format!("status at {seconds}s: {error}"))?;
        active_link(&self.app)?
            .set_pvp_status_receipt_for_test(self.start + Duration::from_secs(seconds))
            .ok_or("PvP status receipt")?;
        Ok(())
    }

    fn finish_captures(&mut self, seconds: u64) -> TestResult<()> {
        self.frame(seconds);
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

async fn replay(case: &Case, placements: bool, order: Order, gap: u64) -> TestResult<usize> {
    let attributed = placements || case.hits.iter().any(Option::is_some);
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
    let mut replay = Replay {
        app,
        peer,
        start,
        sequence: 0,
        identified: attributed,
        placements,
    };
    replay.frame(0);
    replay.status(0, &[]).await?;
    replay.frame(0);

    let first = 2;
    let last = first + gap;
    match order {
        Order::HitFirst => {
            replay.hits(first, case.hits).await?;
            replay.finish_captures(first)?;
            replay.status(last, case.situations).await?;
        }
        Order::StatusFirst => {
            replay.frame(first);
            replay.status(first, case.situations).await?;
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
            replay.status(first, case.situations).await?;
            replay.hits(last, after).await?;
        }
    }
    replay.finish_captures(last)?;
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
            // The legacy situation has no identity and cannot consume the hit.
            legacy_captures: 2,
            placed_captures: 1,
        },
        Case {
            name: "two attributed",
            hits: &[Some(17), Some(18)],
            situations: &[17, 18],
            legacy_captures: 4,
            placed_captures: 2,
        },
        Case {
            name: "defensive hit and unrelated paralysis",
            hits: &[Some(17)],
            situations: &[18],
            legacy_captures: 2,
            placed_captures: 2,
        },
        Case {
            name: "one anonymous",
            hits: &[None],
            situations: &[17],
            legacy_captures: 1,
            // With 674 the situation carries an identity even when the hit does not.
            placed_captures: 2,
        },
        Case {
            name: "two anonymous",
            hits: &[None, None],
            situations: &[17, 18],
            legacy_captures: 2,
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
                        for (placements, expected) in
                            [(false, case.legacy_captures), (true, case.placed_captures)]
                        {
                            for order in [Order::HitFirst, Order::StatusFirst, Order::Interleaved] {
                                for gap in [0, 2, 3, 4] {
                                    let context = format!(
                                        "{} with placements={placements}, {order:?}, gap={gap}s",
                                        case.name
                                    );
                                    let count = tokio::time::timeout(
                                        Duration::from_secs(10),
                                        replay(case, placements, order, gap),
                                    )
                                    .await?
                                    .map_err(|error| format!("{context}: {error}"))?;
                                    if count != expected {
                                        failures.push(format!(
                                            "{context}: expected {expected}, got {count}"
                                        ));
                                    }
                                }
                            }
                        }
                    }
                    assert!(failures.is_empty(), "{}", failures.join("\n"));
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "PvP screenshot matrix panicked")?
}
