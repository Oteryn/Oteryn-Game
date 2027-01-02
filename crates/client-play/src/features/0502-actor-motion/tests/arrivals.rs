//! When a step ends: with the server's duration, with its refusal, or not at all under paralysis.
use super::{
    own_walk::{STEP_MS, citizen},
    *,
};
use crate::input::StepDir;
use oteryn_client_simulation::movement::{DEFAULT_GROUND_SPEED, StepSpeedTable};
use wire::{CommandStatus, world_spatial::StepDisposition};

const FRAME_MS: u32 = 16;
/// These tests run whole shell ticks, which colour the outfits.
const WHITE: &[[u8; 3]] = &[[255; 3]];

/// What the server sends for a step at `speed` on plain ground.
fn server_duration(speed: u16) -> Result<u32, Failure> {
    let duration = StepSpeedTable::embedded()
        .and_then(|table| table.step_duration(speed, DEFAULT_GROUND_SPEED))
        .ok_or("step duration")?;
    Ok(u32::try_from(duration.as_millis())?)
}

/// The time of the first frame of a step that starts at `start` in which `arrived` holds.
fn arrival(
    client: &mut Client,
    start: Instant,
    arrived: impl Fn(&Client, Instant) -> Result<bool, Failure>,
) -> Result<u32, Failure> {
    for elapsed in (0..5_000).step_by(FRAME_MS as usize) {
        let now = start + Duration::from_millis(u64::from(elapsed));
        client.frame(now)?;
        if arrived(client, now)? {
            return Ok(elapsed);
        }
    }
    Err("the step never ends".into())
}

/// A slow and a fast straight step, and a diagonal one, which costs three straight ones.
type TimedStep = ((StepDirection, [i32; 2]), u32);

/// How long the client draws a step of `duration`: a diagonal one as long as a straight one.
fn drawn([dx, dy]: [i32; 2], duration: u32) -> u32 {
    if dx != 0 && dy != 0 {
        duration / 3
    } else {
        duration
    }
}

fn timed_steps() -> Result<[TimedStep; 3], Failure> {
    let (slow, fast) = (server_duration(110)?, server_duration(400)?);
    assert!(slow > fast + FRAME_MS, "{slow} ms and {fast} ms");
    // The wire knows four facings: a diagonal step faces east or west.
    let diagonal = (StepDirection::East, [1, -1]);
    Ok([(EAST, slow), (EAST, fast), (diagonal, 3 * slow)])
}

impl Client {
    /// The own actor as the server last sent it.
    pub(super) fn own_entry(&self) -> Result<WorldSpatialEntity, Failure> {
        let entry = self
            .view
            .appearances
            .iter()
            .find(|entry| entry.entity.entity.identity == id(4))
            .ok_or("own entry")?;
        Ok(entry.entity)
    }

    /// The own actor, whose steps the server expects to take `duration`; none are possible at 0.
    fn own_with_forecast(&self, duration: u32) -> Result<WorldSpatialEntity, Failure> {
        let own = self.own_entry()?;
        Ok(WorldSpatialEntity {
            motion: Some(ActorMotion {
                prewalk_ms: [duration; 8],
                ..own.motion.unwrap_or_default()
            }),
            ..own
        })
    }
}

#[test]
fn another_actor_arrives_when_the_server_says() -> TestResult {
    async fn scenario(mut client: Client, remotes: [Remote; 2]) -> TestResult {
        let mut now = Instant::now();
        client.frame(now)?;
        for mut remote in remotes {
            for (step, duration) in timed_steps()? {
                remote.step(step, duration);
                client.receive(&remote).await?;
                let to = client.tile(&remote);
                let duration = drawn(step.1, duration);
                let took = arrival(&mut client, now, |client, _| {
                    Ok(near(remote.drawn(&client.view)?.1, to))
                })?;
                assert!(
                    (duration..duration + FRAME_MS).contains(&took),
                    "{:?} needs {took} ms for a {duration} ms step {:?}",
                    remote.entity.kind,
                    step.1
                );
                now += Duration::from_millis(u64::from(took));
            }
        }
        Ok(())
    }
    run(scenario)
}

#[test]
fn the_player_arrives_when_the_server_says() -> TestResult {
    async fn scenario(mut client: Client, [_, landmark]: [Remote; 2]) -> TestResult {
        let now = Instant::now();
        client.frame(now)?;
        let side = client.view.scene().view().tile_px() as f32;
        let mut target = client.own_on_map(&landmark, now)?;
        for ((direction, [dx, dy]), duration) in timed_steps()? {
            let mut own = client.own_entry()?;
            own.position.x += dx;
            own.position.y += dy;
            if let EntityDetail::Actor {
                direction: facing, ..
            } = &mut own.detail
            {
                *facing = direction;
            }
            let motion = own.motion.unwrap_or_default();
            let stepped = ActorMotion {
                translation_revision: motion.translation_revision + 1,
                step_duration_ms: duration,
                ..motion
            };
            own.motion = Some(stepped);
            client.push_own(own).await?;
            let start = client
                .view
                .walk_started()
                .ok_or("the server step does not walk")?;
            target = [target[0] + side * dx as f32, target[1] + side * dy as f32];
            let took = arrival(&mut client, start, |client, now| {
                Ok(near(client.own_on_map(&landmark, now)?, target))
            })?;
            let duration = drawn([dx, dy], duration);
            assert!(
                (duration..duration + FRAME_MS).contains(&took),
                "the player needs {took} ms for a {duration} ms step {:?}",
                [dx, dy]
            );
            // A relocation to the same tile ends the walk, whose clock runs in real time.
            own.motion = Some(ActorMotion {
                translation_revision: stepped.translation_revision + 1,
                step_duration_ms: 0,
                ..stepped
            });
            client.push_own(own).await?;
            assert_eq!(client.view.walk_started(), None);
        }
        Ok(())
    }
    run(scenario)
}

/// The step starts with the key press, before the server answers. A refusal takes it back.
#[test]
fn a_refused_step_returns_to_the_tile_it_started_from() -> TestResult {
    async fn scenario(
        mut client: Client,
        landmark: Remote,
        art: Vec<Art>,
        standing: usize,
    ) -> TestResult {
        let now = Instant::now();
        client.frame(now)?;
        let side = client.view.scene().view().tile_px() as f32;
        let from = client.own_on_map(&landmark, now)?;
        let origin = client.view.own();
        client.push_own(client.own_with_forecast(STEP_MS)?).await?;
        for (key, (facing, [dx, dy]), status, disposition) in [
            (
                StepDir::West,
                WEST,
                CommandStatus::Rejected,
                StepDisposition::Rejected,
            ),
            (
                StepDir::South,
                SOUTH,
                CommandStatus::Accepted,
                StepDisposition::Blocked,
            ),
        ] {
            // The last refusal still holds the player for a moment.
            client.view.steps.unlock();
            client.view.arrow(key);
            client.tick()?;
            let start = client
                .view
                .walk_started()
                .ok_or("the step waits for the server")?;
            let command = client.sent_step().await?;
            for elapsed in [0_u32, 100, 200] {
                let now = start + Duration::from_millis(u64::from(elapsed));
                client.frame(now)?;
                let at = client.own_on_map(&landmark, now)?;
                let part = side * elapsed as f32 / STEP_MS as f32;
                let expected = [from[0] + part * dx as f32, from[1] + part * dy as f32];
                assert!(
                    near(at, expected),
                    "{elapsed} ms after the key the player is at {at:?}, not at {expected:?}"
                );
                assert!(
                    client
                        .own_frames(&art)
                        .iter()
                        .any(|frame| *frame >= standing && art[*frame].direction == pattern(facing)),
                    "{elapsed} ms after the key the player must walk {facing:?}"
                );
            }
            // The client ticks in real time, so the refusal must not come before the last frame.
            tokio::time::sleep_until((start + Duration::from_millis(200)).into()).await;
            client.answer_step(command, status, disposition).await?;
            client.tick_until(|view| view.own() == origin).await?;
            let refused = Instant::now();
            for elapsed in [0, 16, 100, STEP_MS, STEP_MS + 200] {
                let now = refused + Duration::from_millis(u64::from(elapsed));
                client.frame(now)?;
                assert_eq!(client.view.camera_offset(now), None, "{disposition:?}");
                let at = client.own_on_map(&landmark, now)?;
                assert!(
                    near(at, from),
                    "{disposition:?}: the player must be back at {from:?}, not at {at:?}"
                );
                // `Creature::terminateWalk` puts the feet down one server beat later.
                let stands = client
                    .own_frames(&art)
                    .iter()
                    .any(|frame| *frame < standing);
                assert_eq!(
                    stands,
                    elapsed >= 100,
                    "{disposition:?}: the feet of the player {elapsed} ms after the refusal"
                );
            }
            // The next step starts in real time, never before a frame that is already drawn.
            let drawn = refused + Duration::from_millis(u64::from(STEP_MS + 200));
            tokio::time::sleep_until(drawn.into()).await;
        }
        Ok(())
    }
    let (art, standing) = citizen()?;
    let setup = Setup {
        palette: WHITE,
        ..Setup::default()
    };
    run_with(setup, move |client, [_, landmark]| {
        scenario(client, landmark, art, standing)
    })
}

/// Paralysis hits in the middle of a step. The key stays down, and the server refuses each try.
#[test]
fn a_held_key_never_slides_a_paralysed_player() -> TestResult {
    async fn scenario(mut client: Client, [_, landmark]: [Remote; 2]) -> TestResult {
        let now = Instant::now();
        client.frame(now)?;
        let from = client.own_on_map(&landmark, now)?;
        client.push_own(client.own_with_forecast(STEP_MS)?).await?;
        client.view.arrow(StepDir::West);
        client.tick()?;
        let start = client
            .view
            .walk_started()
            .ok_or("the step waits for the server")?;
        let mut command = client.sent_step().await?;
        let halfway = start + Duration::from_millis(u64::from(STEP_MS / 2));
        client.frame(halfway)?;
        assert!(!near(client.own_on_map(&landmark, halfway)?, from));

        let paralysed = client.own_with_forecast(0)?;
        client
            .send_visibility(OWN, Vec::new(), vec![paralysed], Vec::new())
            .await?;
        for refusals in 1..=3 {
            client
                .answer_step(command, CommandStatus::Rejected, StepDisposition::Rejected)
                .await?;
            client
                .tick_until(|view| {
                    let replies = view.step_receipt().map(|receipt| receipt.accepted_move().0);
                    replies == Some(refusals)
                        && view
                            .appearances
                            .iter()
                            .any(|entry| entry.entity == paralysed)
                })
                .await?;
            for waiting in [false, true] {
                if waiting {
                    client.view.steps.unlock();
                    client.view.arrow(StepDir::West);
                    client.tick()?;
                }
                let now = Instant::now();
                for elapsed in [0, 16, 100, 200, STEP_MS, STEP_MS + 200] {
                    let now = now + Duration::from_millis(u64::from(elapsed));
                    client.frame(now)?;
                    let at = client.own_on_map(&landmark, now)?;
                    assert!(
                        near(at, from),
                        "after {refusals} refusals, trying again: {waiting}, \
                         the player slid from {from:?} to {at:?}"
                    );
                }
            }
            command = client.sent_step().await?;
        }
        Ok(())
    }
    let setup = Setup {
        palette: WHITE,
        ..Setup::default()
    };
    run_with(setup, scenario)
}
