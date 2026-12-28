//! The player's own confirmed step, from the arrow key to the sprite batch and the camera.
use super::*;
use crate::input::StepDir;
use oteryn_session::read_frame;

const CITIZEN: u32 = 128;
const STEP_MS: u32 = 400;

/// The own outfit's frames, and how many of them are the standing ones that come first.
fn citizen() -> Result<(Vec<Art>, usize), Failure> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<_, Failure> {
            let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
            let store = AssetStore::open_pinned(
                &root.join("content/assets/files"),
                &root.join(MANIFEST_PATH),
                MANIFEST_SHA256,
            )?;
            let catalog = Catalog::load(&store)?;
            let index = AppearanceIndex::load(&store, &catalog)?;
            let standing = index
                .outfit_preview(CITIZEN, false)
                .ok_or("own outfit")?
                .phases;
            let mut sheets = SpriteSheets::new(store, catalog);
            let art = artwork(&index, &mut sheets, CITIZEN)?;
            Ok((art, usize::try_from(standing * 4)?))
        })?
        .join()
        .map_err(|_| "own artwork thread panicked")?
}

impl Client {
    /// Which of `art` the own character shows, whole, on its tile at the screen centre.
    fn own_frames(&self, art: &[Art]) -> Vec<usize> {
        let scene = self.view.scene();
        let side = scene.view().tile_px() as f32;
        let scale = side / 32.;
        let tile = scene.view().tile_to_screen(self.view.own());
        // The camera scrolls everything but these quads.
        let own: Vec<_> = scene
            .player_quads()
            .iter()
            .flat_map(|range| &scene.sprites().instances()[range.clone()])
            .filter(|quad| quad.size == [side; 2])
            .map(|quad| (quad.position, quad_rgba(scene.atlas(), quad.uv)))
            .collect();
        (0..art.len())
            .filter(|frame| {
                art[*frame].cells.iter().all(|(offset, rgba)| {
                    let at = [
                        tile[0] + offset[0] as f32 * scale,
                        tile[1] + offset[1] as f32 * scale,
                    ];
                    own.iter()
                        .any(|(position, drawn)| near(*position, at) && drawn == rgba)
                })
            })
            .collect()
    }

    /// Where the own character is on the map: its tile seen from a standing landmark, both as
    /// they appear on the screen at `now`.
    fn own_on_map(&self, landmark: &Remote, now: Instant) -> Result<[f32; 2], Failure> {
        let own = self.view.scene().view().tile_to_screen(self.view.own());
        let camera = self.view.camera_offset(now).unwrap_or([0.; 2]);
        let (_, mark) = landmark.drawn(&self.view)?;
        Ok([own[0] - mark[0] - camera[0], own[1] - mark[1] - camera[1]])
    }

    /// The server moves the own actor in one visibility delta.
    async fn push_own(&mut self, own: WorldSpatialEntity) -> TestResult {
        let payload = entities::encode_world_spatial_entities_delta_with_fields(
            &WorldSpatialEntitiesDelta {
                content_generation: [1; 32],
                actor_position: own.position,
                enter: Vec::new(),
                update: vec![own],
                leave: Vec::new(),
            },
            entities::EntityFields::selected(CAPS),
            &entities::EntityLights::new(),
        )
        .map_err(|error| format!("visibility: {error:?}"))?;
        let moved = wire::encode_state_delta(
            1,
            self.revision,
            world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            self.revision,
            self.revision + 1,
            entities::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            &payload,
        )?;
        self.revision += 1;
        write_frame(&mut self.peer, &moved).await?;
        while !self
            .view
            .appearances
            .iter()
            .any(|entry| entry.entity == own)
        {
            tokio::task::yield_now().await;
            self.poll()?;
        }
        Ok(())
    }

    /// Sends an arrow step west; the server accepts it, then publishes the new own position.
    async fn step_west(&mut self) -> TestResult {
        let to = ActorPosition {
            x: 99,
            y: 100,
            floor: 7,
        };
        self.view.arrow(StepDir::West);
        assert_eq!(self.view.send_step()?, Some(StepDir::West));
        assert!(self.link.try_ordered_step(StepDir::West));
        let sent = read_frame(&mut self.peer).await?;
        let command = wire::decode_wire_envelope(&sent)?.client_command(1)?;
        assert_eq!(
            command.command_type,
            world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
        );
        let accepted = wire::encode_command_result(
            1,
            self.revision,
            command.command_id,
            wire::CommandStatus::Accepted,
            &world_spatial::encode_step_outcome(
                CAPS,
                world_spatial::StepDisposition::Moved,
                STEP_MS,
            ),
        )?;
        write_frame(&mut self.peer, &accepted).await?;
        let own = WorldSpatialEntity {
            motion: Some(ActorMotion {
                translation_revision: ActorMotion::default().translation_revision + 1,
                step_duration_ms: STEP_MS,
                ..ActorMotion::default()
            }),
            display_name: None,
            kind: EntityKind::Player,
            entity: EntityRef {
                identity: id(4),
                generation: 1,
            },
            position: to,
            detail: EntityDetail::Actor {
                direction: StepDirection::West,
                appearance_ref: 1,
                health_percent: 100,
            },
        };
        let payload = entities::encode_world_spatial_entities_delta_with_fields(
            &WorldSpatialEntitiesDelta {
                content_generation: [1; 32],
                actor_position: to,
                enter: Vec::new(),
                update: vec![own],
                leave: Vec::new(),
            },
            entities::EntityFields::selected(CAPS),
            &entities::EntityLights::new(),
        )
        .map_err(|error| format!("visibility: {error:?}"))?;
        let moved = wire::encode_state_delta(
            1,
            self.revision + 1,
            world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            self.revision,
            self.revision + 1,
            entities::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            &payload,
        )?;
        write_frame(&mut self.peer, &moved).await?;
        while self.view.own() != TileCoord::new(to.x, to.y)
            || !self
                .view
                .appearances
                .iter()
                .any(|entry| entry.entity == own)
        {
            tokio::task::yield_now().await;
            while let Some(event) = self.link.poll() {
                match event {
                    PlayEvent::Pushed(pushed) => self.view.apply_pushed(&pushed)?,
                    PlayEvent::Stepped(outcome) => self.view.apply(&outcome)?,
                    PlayEvent::ActionFeedback(_) => {}
                    other => return Err(format!("unexpected session event {other:?}").into()),
                }
            }
        }
        Ok(())
    }
}

#[test]
fn own_step_walks_from_tile_to_tile_and_stops_on_the_new_one() -> TestResult {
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
        assert!(
            client
                .own_frames(&art)
                .iter()
                .any(|frame| *frame < standing && art[*frame].direction == 2),
            "the player joins standing and facing south"
        );

        client.step_west().await?;
        let start = client
            .view
            .walk_started()
            .ok_or("the confirmed step does not walk")?;
        let mut last = from[0];
        let mut poses = std::collections::BTreeSet::new();
        for elapsed in (0..STEP_MS).step_by(25) {
            let now = start + Duration::from_millis(u64::from(elapsed));
            client.frame(now)?;
            let at = client.own_on_map(&landmark, now)?;
            let expected = from[0] - side * elapsed as f32 / STEP_MS as f32;
            assert!(
                near(at, [expected, from[1]]),
                "{elapsed} ms into the step the player is at {at:?}, not {expected}"
            );
            assert!(
                elapsed == 0 || at[0] < last,
                "{elapsed} ms into the step the player went from {last} to {}",
                at[0]
            );
            last = at[0];
            let mut frames = client.own_frames(&art);
            frames.retain(|frame| *frame >= standing && art[*frame].direction == 3);
            assert!(
                !frames.is_empty(),
                "{elapsed} ms into the step the player must walk west"
            );
            poses.insert(frames);
        }
        assert!(poses.len() > 1, "the walk animation does not advance");

        for elapsed in [STEP_MS, STEP_MS + 200] {
            let now = start + Duration::from_millis(u64::from(elapsed));
            client.frame(now)?;
            assert_eq!(client.view.camera_offset(now), None);
            let at = client.own_on_map(&landmark, now)?;
            assert!(
                near(at, [from[0] - side, from[1]]),
                "{elapsed} ms after the start the player must be on the new tile, not at {at:?}"
            );
            assert!(
                client
                    .own_frames(&art)
                    .iter()
                    .any(|frame| *frame < standing && art[*frame].direction == 3),
                "the player must stand facing west when the step is over"
            );
        }
        Ok(())
    }
    let (art, standing) = citizen()?;
    run(move |client, [_, landmark]| scenario(client, landmark, art, standing))
}

/// The server walks the player on a clicked route: each step reaches the client while the last
/// one is still being drawn, as network jitter makes it do.
#[test]
fn own_steps_in_a_row_flow_without_a_jump_or_a_stop() -> TestResult {
    const PACE_MS: u32 = 200;
    async fn scenario(
        mut client: Client,
        landmark: Remote,
        art: Vec<Art>,
        standing: usize,
    ) -> TestResult {
        let now = Instant::now();
        client.frame(now)?;
        let side = client.view.scene().view().tile_px() as f32;
        let mut own = client
            .view
            .appearances
            .iter()
            .find(|entry| entry.entity.kind == EntityKind::Player)
            .ok_or("own entry")?
            .entity;
        let mut target = client.own_on_map(&landmark, now)?;
        let mut leg: Option<([f32; 2], Instant)> = None;
        // Straight, a corner, and then every other direction.
        for (step, (direction, [dx, dy])) in [
            WEST,
            WEST,
            SOUTH,
            (StepDirection::NorthWest, [-1, -1]),
            (StepDirection::SouthEast, [1, 1]),
            EAST,
            NORTH,
            (StepDirection::NorthEast, [1, -1]),
            (StepDirection::SouthWest, [-1, 1]),
        ]
        .into_iter()
        .enumerate()
        {
            if let Some((_, start)) = leg {
                let due = start + Duration::from_millis(u64::from(PACE_MS * 3 / 4));
                tokio::time::sleep_until(due.into()).await;
            }
            own.position.x += dx;
            own.position.y += dy;
            if let EntityDetail::Actor {
                direction: facing, ..
            } = &mut own.detail
            {
                *facing = direction;
            }
            let motion = own.motion.unwrap_or_default();
            own.motion = Some(ActorMotion {
                translation_revision: motion.translation_revision + 1,
                step_duration_ms: PACE_MS,
                ..motion
            });
            client.push_own(own).await?;
            let start = client
                .view
                .walk_started()
                .ok_or("the server step does not walk")?;
            // Where the last step had brought the player when this one began.
            let from = leg.map_or(target, |(from, began)| {
                let part = start.duration_since(began).as_secs_f32() * 1_000. / PACE_MS as f32;
                let part = part.min(1.);
                [
                    from[0] + (target[0] - from[0]) * part,
                    from[1] + (target[1] - from[1]) * part,
                ]
            });
            target = [target[0] + side * dx as f32, target[1] + side * dy as f32];
            let facing = pattern(match direction {
                StepDirection::NorthEast | StepDirection::SouthEast => StepDirection::East,
                other => other,
            });
            for elapsed in (0..PACE_MS).step_by(20) {
                let now = start + Duration::from_millis(u64::from(elapsed));
                client.frame(now)?;
                let at = client.own_on_map(&landmark, now)?;
                let part = elapsed as f32 / PACE_MS as f32;
                let expected = [
                    from[0] + (target[0] - from[0]) * part,
                    from[1] + (target[1] - from[1]) * part,
                ];
                assert!(
                    (at[0] - expected[0]).abs() < 0.1 && (at[1] - expected[1]).abs() < 0.1,
                    "{elapsed} ms into step {step} the player is at {at:?}, not at {expected:?}"
                );
                assert!(
                    client
                        .own_frames(&art)
                        .iter()
                        .any(|frame| *frame >= standing && art[*frame].direction == facing),
                    "{elapsed} ms into step {step} the player must walk {direction:?}"
                );
            }
            leg = Some((from, start));
        }
        Ok(())
    }
    let (art, standing) = citizen()?;
    run(move |client, [_, landmark]| scenario(client, landmark, art, standing))
}
