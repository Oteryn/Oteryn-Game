//! Another actor's facing and steps, from server frames through the session to the sprite batch.
//! What is drawn is told by the pixels on the screen, never by the client's own actor state.
use super::{
    TestResult,
    mount_refusal::{CAPS, DEADLINE, id, send_join_with},
};
use crate::play::{PlayEvent, PlayLink, PlayView, play_channel, run_session};
use oteryn_client_assets::{
    AppearanceIndex, AssetStore, Catalog, SpriteSheets,
    world::{MANIFEST_PATH, MANIFEST_SHA256},
};
use oteryn_renderer::{AtlasImage, TileCoord};
use oteryn_session::{
    ActorPosition, Admission, EntityDetail, EntityKind, EntityRef, Session, StepDirection,
    WorldSpatialEntitiesDelta, WorldSpatialEntity, actor_motion::ActorMotion, test_support::wire,
    write_frame,
};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    time::{Duration, Instant},
};
use tokio::io::DuplexStream;
use wire::{
    entity_names::{CAPABILITY_WORLD_SPATIAL_ENTITIES_V2, EntityDisplayName},
    world_map::WorldMapViewSnapshot,
    world_spatial, world_spatial_entities as entities,
};

#[path = "anomalies.rs"]
mod anomalies;
#[path = "arrivals.rs"]
mod arrivals;
#[path = "batch31_object_marks.rs"]
mod batch31_object_marks;
#[path = "departures.rs"]
mod departures;
#[path = "map_stack.rs"]
mod map_stack;
#[path = "map_walk.rs"]
mod map_walk;
#[path = "marks_follow.rs"]
mod marks_follow;
#[path = "outfit_colours.rs"]
mod outfit_colours;
#[path = "own_walk.rs"]
mod own_walk;
#[path = "skulls.rs"]
mod skulls;

type Failure = Box<dyn std::error::Error + Send + Sync>;

/// Where the player joins.
const OWN: ActorPosition = ActorPosition {
    x: 100,
    y: 100,
    floor: 7,
};
const RAT: u32 = 21;
const MAGE: u32 = 130;
const NORTH: (StepDirection, [i32; 2]) = (StepDirection::North, [0, -1]);
const EAST: (StepDirection, [i32; 2]) = (StepDirection::East, [1, 0]);
const SOUTH: (StepDirection, [i32; 2]) = (StepDirection::South, [0, 1]);
const WEST: (StepDirection, [i32; 2]) = (StepDirection::West, [-1, 0]);

/// The sprite pattern of a direction in the asset files.
fn pattern(direction: StepDirection) -> u32 {
    match direction {
        StepDirection::North => 0,
        StepDirection::East => 1,
        StepDirection::South => 2,
        _ => 3,
    }
}

/// One animation frame of an outfit: its cells, offset from the tile in unscaled pixels.
struct Art {
    direction: u32,
    /// How far north west of its tile the outfit is drawn.
    displacement: [i32; 2],
    cells: Vec<([i32; 2], Vec<u8>)>,
}

/// Every standing and walking frame of `look_type`, read from the asset files.
fn artwork(
    index: &AppearanceIndex,
    sheets: &mut SpriteSheets,
    look_type: u32,
) -> Result<Vec<Art>, Failure> {
    let mut art = Vec::new();
    for moving in [false, true] {
        let look = index
            .outfit_preview(look_type, moving)
            .ok_or("outfit artwork")?;
        assert_eq!(look.pattern_width, 4, "one pattern per direction");
        for phase in 0..look.phases {
            for direction in 0..4 {
                let row = phase * look.pattern_depth * look.pattern_height * look.pattern_width;
                let at = usize::try_from((row + direction) * look.layers)?;
                let sprite = *look.sprite_ids.get(at).ok_or("outfit sprite")?;
                let (width, height) = sheets.layout(sprite)?.cells();
                let mut cells = Vec::new();
                for y in 0..height {
                    for x in 0..width {
                        cells.push((
                            [
                                (x as i32 + 1 - width as i32) * 32 - look.displacement_x as i32,
                                (y as i32 + 1 - height as i32) * 32 - look.displacement_y as i32,
                            ],
                            sheets.cell_rgba(sprite, x, y)?,
                        ));
                    }
                }
                art.push(Art {
                    direction,
                    displacement: [look.displacement_x as i32, look.displacement_y as i32],
                    cells,
                });
            }
        }
    }
    Ok(art)
}

/// The atlas pixels a quad shows.
fn quad_rgba(atlas: &AtlasImage, uv: [f32; 4]) -> Vec<u8> {
    let (px, width) = (atlas.cell_px() as usize, atlas.width() as usize);
    let left = (uv[0] * width as f32).round() as usize;
    let top = (uv[1] * atlas.height() as f32).round() as usize;
    (top..top + px)
        .flat_map(|y| {
            let at = (y * width + left) * 4;
            atlas.rgba()[at..at + px * 4].iter().copied()
        })
        .collect()
}

fn near(a: [f32; 2], b: [f32; 2]) -> bool {
    (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01
}

/// Another actor as the server holds it.
struct Remote {
    entity: WorldSpatialEntity,
    look_type: u32,
    art: Vec<Art>,
}

impl Remote {
    fn turn(&mut self, to: StepDirection) {
        if let EntityDetail::Actor { direction, .. } = &mut self.entity.detail {
            *direction = to;
        }
    }

    fn step(&mut self, (direction, [dx, dy]): (StepDirection, [i32; 2]), step_duration_ms: u32) {
        self.turn(direction);
        self.entity.position.x += dx;
        self.entity.position.y += dy;
        let motion = self.entity.motion.unwrap_or_default();
        self.entity.motion = Some(ActorMotion {
            translation_revision: motion.translation_revision + 1,
            step_duration_ms,
            ..motion
        });
    }

    /// Everywhere the outfit is drawn: the direction it faces and the screen position of its tile.
    fn sightings(&self, view: &PlayView) -> Result<Vec<(u32, [f32; 2])>, Failure> {
        let scene = view.scene();
        let side = scene.view().tile_px() as f32;
        let scale = side / 32.;
        let quads: Vec<_> = scene
            .sprites()
            .instances()
            .iter()
            .filter(|quad| quad.size == [side; 2])
            .map(|quad| (quad.position, quad_rgba(scene.atlas(), quad.uv)))
            .collect();
        let mut found: Vec<(u32, [f32; 2])> = Vec::new();
        for art in &self.art {
            let (anchor, pixels) = art
                .cells
                .iter()
                .find(|(_, rgba)| rgba.iter().skip(3).step_by(4).any(|alpha| *alpha != 0))
                .ok_or("empty outfit frame")?;
            for (position, _) in quads.iter().filter(|(_, rgba)| rgba == pixels) {
                let tile = [
                    position[0] - anchor[0] as f32 * scale,
                    position[1] - anchor[1] as f32 * scale,
                ];
                let whole = art.cells.iter().all(|(offset, rgba)| {
                    let at = [
                        tile[0] + offset[0] as f32 * scale,
                        tile[1] + offset[1] as f32 * scale,
                    ];
                    quads
                        .iter()
                        .any(|(position, drawn)| near(*position, at) && drawn == rgba)
                });
                // Animation phases may share a sprite.
                let known = found
                    .iter()
                    .any(|(direction, at)| *direction == art.direction && near(*at, tile));
                if whole && !known {
                    found.push((art.direction, tile));
                }
            }
        }
        Ok(found)
    }

    /// The direction the drawn sprite faces and the screen position of the tile it stands on.
    fn drawn(&self, view: &PlayView) -> Result<(u32, [f32; 2]), Failure> {
        let found = self.sightings(view)?;
        match found.as_slice() {
            [drawn] => Ok(*drawn),
            _ => Err(format!("outfit {} is drawn at {found:?}", self.look_type).into()),
        }
    }
}

/// The asset files as the client reads them.
fn assets() -> Result<(AppearanceIndex, SpriteSheets), Failure> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let store = AssetStore::open_pinned(
        &root.join("content/assets/files"),
        &root.join(MANIFEST_PATH),
        MANIFEST_SHA256,
    )?;
    let catalog = Catalog::load(&store)?;
    let index = AppearanceIndex::load(&store, &catalog)?;
    Ok((index, SpriteSheets::new(store, catalog)))
}

/// A creature west of the player and an NPC east of it.
fn remotes() -> Result<[Remote; 2], Failure> {
    let (index, mut sheets) = assets()?;
    let mut remote = |marker, kind, look_type, appearance_ref, direction, x| {
        Ok::<_, Failure>(Remote {
            entity: WorldSpatialEntity {
                motion: Some(ActorMotion::default()),
                display_name: None,
                kind,
                entity: EntityRef {
                    identity: id(marker),
                    generation: 1,
                },
                position: ActorPosition {
                    x,
                    y: 101,
                    floor: 7,
                },
                detail: EntityDetail::Actor {
                    direction,
                    appearance_ref,
                    health_percent: 100,
                },
            },
            look_type,
            art: artwork(&index, &mut sheets, look_type)?,
        })
    };
    Ok([
        remote(5, EntityKind::Creature, RAT, 2, StepDirection::West, 96)?,
        remote(6, EntityKind::Npc, MAGE, 3, StepDirection::East, 102)?,
    ])
}

/// What the server selects and sends when the player joins.
struct Setup {
    caps: &'static [u32],
    /// Every outfit is sent with the first of these colours; white leaves the artwork as it is.
    palette: &'static [[u8; 3]],
    map: Option<WorldMapViewSnapshot>,
    /// Whether the others are players too.
    players: bool,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            caps: CAPS,
            palette: &[[0; 3]],
            map: None,
            players: false,
        }
    }
}

/// The client side of an admitted session, with the server's end of its connection.
struct Client {
    peer: DuplexStream,
    link: PlayLink,
    view: PlayView,
    caps: &'static [u32],
    /// The last sequence the server used.
    sequence: u64,
    /// The revision of each domain that the server changed since the join.
    revisions: BTreeMap<u32, u64>,
}

impl Client {
    async fn admit(mut view: PlayView, others: &[Remote], setup: &Setup) -> Result<Self, Failure> {
        let others: Vec<_> = others
            .iter()
            .map(|remote| (remote.entity, remote.look_type))
            .collect();
        let (client, mut peer) = tokio::io::duplex(64 * 1024);
        let (session, joined) = tokio::join!(
            Session::admit(
                client,
                Admission {
                    appearance_items: None,
                    schema_revision: 1,
                    character_id: wire::CharacterId::decode(&id(4))?,
                    admission_material: b"grant",
                    client_build_id: "remote-actor-test",
                    supported_capabilities: setup.caps,
                    deadline: DEADLINE,
                },
            ),
            send_join_with(
                &mut peer,
                setup.caps,
                &others,
                setup.palette,
                setup.map.as_ref()
            ),
        );
        joined?;
        let session = session?;
        view = view.with_join_scene(&session)?;
        let (link, commands, outbox) = play_channel();
        tokio::spawn(run_session(session, commands, outbox));
        while link.riding().is_none() {
            tokio::task::yield_now().await;
        }
        let mut client = Self {
            peer,
            link,
            view,
            caps: setup.caps,
            sequence: 0,
            revisions: BTreeMap::new(),
        };
        client.poll()?;
        Ok(client)
    }

    /// Applies what the session task delivered, as a shell tick does.
    fn poll(&mut self) -> TestResult {
        while let Some(event) = self.link.poll() {
            match event {
                PlayEvent::Pushed(pushed) => self.view.apply_pushed(&pushed)?,
                PlayEvent::Stepped(outcome) => self.view.apply(&outcome)?,
                PlayEvent::ActionFeedback(_) => {}
                other => return Err(format!("unexpected session event {other:?}").into()),
            }
        }
        Ok(())
    }

    /// Polls until the client applied what the server sent.
    async fn until(&mut self, done: impl Fn(&PlayView) -> bool) -> TestResult {
        while !done(&self.view) {
            tokio::task::yield_now().await;
            self.poll()?;
        }
        Ok(())
    }

    /// One whole shell tick, which also sends what the player asked for.
    fn tick(&mut self) -> TestResult {
        self.view
            .tick(&self.link)
            .map_err(|end| format!("the session ended: {end:?}").into())
    }

    /// Ticks until the client shows what the server sent.
    async fn tick_until(&mut self, done: impl Fn(&PlayView) -> bool) -> TestResult {
        loop {
            self.tick()?;
            if done(&self.view) {
                return Ok(());
            }
            tokio::task::yield_now().await;
        }
    }

    async fn send_delta(&mut self, domain: u32, delta_type: u32, payload: &[u8]) -> TestResult {
        self.sequence += 1;
        let revision = self.revisions.entry(domain).or_insert(1);
        let frame = wire::encode_state_delta(
            1,
            self.sequence,
            domain,
            *revision,
            *revision + 1,
            delta_type,
            payload,
        )?;
        *revision += 1;
        write_frame(&mut self.peer, &frame).await?;
        Ok(())
    }

    /// One visibility delta of the server, with the player at `own`.
    async fn send_visibility(
        &mut self,
        own: ActorPosition,
        enter: Vec<WorldSpatialEntity>,
        update: Vec<WorldSpatialEntity>,
        leave: Vec<EntityRef>,
    ) -> TestResult {
        let payload = entities::encode_world_spatial_entities_delta_with_fields(
            &WorldSpatialEntitiesDelta {
                content_generation: [1; 32],
                actor_position: own,
                enter,
                update,
                leave,
            },
            entities::EntityFields::selected(self.caps),
            &entities::EntityLights::new(),
        )
        .map_err(|error| format!("visibility: {error:?}"))?;
        self.send_delta(
            world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            entities::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            &payload,
        )
        .await
    }

    /// The server updates `remote` in one visibility delta; returns once the client applied it.
    async fn receive(&mut self, remote: &Remote) -> TestResult {
        let entity = remote.entity;
        self.send_visibility(OWN, Vec::new(), vec![entity], Vec::new())
            .await?;
        self.until(|view| view.appearances.iter().any(|entry| entry.entity == entity))
            .await
    }

    /// Draws the frame of a shell tick at `now`.
    fn frame(&mut self, now: Instant) -> TestResult {
        self.view.advance_presentation(now)?;
        self.check_frame()
    }

    /// Where the server's tile of `remote` is on the screen.
    fn tile(&self, remote: &Remote) -> [f32; 2] {
        let position = remote.entity.position;
        self.view
            .scene()
            .view()
            .tile_to_screen(TileCoord::new(position.x, position.y))
    }

    /// The upper left corner of the bar of `remote` on the map.
    fn bar_corner(&self, remote: &Remote) -> [f32; 2] {
        let position = remote.entity.position;
        let tile = TileCoord::new(position.x, position.y);
        let scene = self.view.scene();
        scene
            .information(Some(remote.entity.entity), tile, 1., 0.)
            .bar
    }

    fn assert_drawn(
        &self,
        remote: &Remote,
        facing: StepDirection,
        at: [f32; 2],
        when: &str,
    ) -> TestResult {
        let kind = remote.entity.kind;
        let (direction, tile) = remote.drawn(&self.view)?;
        assert_eq!(
            direction,
            pattern(facing),
            "{kind:?} must face {facing:?} {when}"
        );
        assert!(
            near(tile, at),
            "{kind:?} must be at {at:?} {when}, not at {tile:?}"
        );
        Ok(())
    }

    /// Draws the frames of a slide from `from` to the server's tile that starts at `start`.
    fn assert_slides(
        &mut self,
        remote: &Remote,
        facing: StepDirection,
        from: [f32; 2],
        start: Instant,
        duration: u32,
    ) -> TestResult {
        self.assert_slides_then(remote, [facing; 2], from, start, duration)
    }

    /// The same slide with one facing while it lasts and another once it is over.
    fn assert_slides_then(
        &mut self,
        remote: &Remote,
        [facing, after]: [StepDirection; 2],
        from: [f32; 2],
        start: Instant,
        duration: u32,
    ) -> TestResult {
        let to = self.tile(remote);
        for elapsed in [
            0,
            duration / 4,
            duration / 2,
            duration * 3 / 4,
            duration - 1,
        ] {
            self.frame(start + Duration::from_millis(u64::from(elapsed)))?;
            let part = elapsed as f32 / duration as f32;
            let at = [
                from[0] + (to[0] - from[0]) * part,
                from[1] + (to[1] - from[1]) * part,
            ];
            let when = format!("{elapsed} ms into a {duration} ms step");
            self.assert_drawn(remote, facing, at, &when)?;
        }
        self.frame(start + Duration::from_millis(u64::from(duration)))?;
        self.assert_drawn(remote, after, to, "when the step is over")?;
        assert_eq!(
            self.view.scene().actor_offset(remote.entity.entity),
            [0.; 2]
        );
        Ok(())
    }
}

fn run<T>(scenario: impl FnOnce(Client, [Remote; 2]) -> T + Send + 'static) -> TestResult
where
    T: Future<Output = TestResult> + 'static,
{
    run_with(Setup::default(), scenario)
}

fn run_with<T>(
    setup: Setup,
    scenario: impl FnOnce(Client, [Remote; 2]) -> T + Send + 'static,
) -> TestResult
where
    T: Future<Output = TestResult> + 'static,
{
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> TestResult {
            let mut remotes = remotes()?;
            for (remote, name) in remotes.iter_mut().zip(["Rat", "Mage"]) {
                if setup.players {
                    remote.entity.kind = EntityKind::Player;
                }
                if setup.caps.contains(&CAPABILITY_WORLD_SPATIAL_ENTITIES_V2) {
                    let name = EntityDisplayName::new(name);
                    remote.entity.display_name =
                        Some(name.map_err(|error| format!("name: {error:?}"))?);
                }
            }
            // Load the artwork before the connection, whose silence deadline runs in real time.
            let mut view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
            view.set_world(anomalies::ground()?)?;
            view.scene
                .prime_visual_assets(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async {
                tokio::time::timeout(Duration::from_secs(60), async {
                    let client = Client::admit(view, &remotes, &setup).await?;
                    scenario(client, remotes).await
                })
                .await?
            })
        })?
        .join()
        .map_err(|_| "remote actor test panicked")?
}

#[test]
fn another_actor_is_drawn_facing_as_sent() -> TestResult {
    async fn scenario(mut client: Client, remotes: [Remote; 2]) -> TestResult {
        let mut now = Instant::now();
        client.frame(now)?;
        let joined = [StepDirection::West, StepDirection::East];
        for (remote, facing) in remotes.iter().zip(joined) {
            client.assert_drawn(remote, facing, client.tile(remote), "after the join")?;
        }
        for mut remote in remotes {
            for (direction, _) in [NORTH, EAST, SOUTH, WEST] {
                remote.turn(direction);
                client.receive(&remote).await?;
                now += Duration::from_millis(50);
                client.frame(now)?;
                client.assert_drawn(&remote, direction, client.tile(&remote), "as sent")?;
            }
        }
        Ok(())
    }
    run(scenario)
}

#[test]
fn another_actor_slides_in_the_step_direction() -> TestResult {
    async fn scenario(mut client: Client, remotes: [Remote; 2]) -> TestResult {
        let mut now = Instant::now();
        client.frame(now)?;
        for (mut remote, duration) in remotes.into_iter().zip([400, 1000]) {
            for step in [NORTH, EAST, SOUTH, WEST] {
                let from = client.tile(&remote);
                remote.step(step, duration);
                client.receive(&remote).await?;
                client.assert_slides(&remote, step.0, from, now, duration)?;
                now += Duration::from_millis(u64::from(duration));
            }
        }
        Ok(())
    }
    run(scenario)
}

#[test]
fn a_second_step_during_the_first_does_not_jump_or_freeze() -> TestResult {
    async fn scenario(mut client: Client, remotes: [Remote; 2]) -> TestResult {
        let mut now = Instant::now();
        client.frame(now)?;
        for mut remote in remotes {
            for second in [EAST, NORTH] {
                remote.step(EAST, 400);
                client.receive(&remote).await?;
                now += Duration::from_millis(200);
                client.frame(now)?;
                let (_, halfway) = remote.drawn(&client.view)?;
                let side = client.view.scene().view().tile_px() as f32;
                let tile = client.tile(&remote);
                assert!(near(halfway, [tile[0] - side / 2., tile[1]]));

                remote.step(second, 400);
                client.receive(&remote).await?;
                client.assert_drawn(&remote, second.0, halfway, "when the second step arrives")?;
                client.assert_slides(&remote, second.0, halfway, now, 400)?;
                now += Duration::from_millis(400);
            }
        }
        Ok(())
    }
    run(scenario)
}

#[test]
fn a_turn_without_a_step_changes_only_the_facing() -> TestResult {
    async fn scenario(mut client: Client, remotes: [Remote; 2]) -> TestResult {
        let mut now = Instant::now();
        client.frame(now)?;
        for mut remote in remotes {
            let tile = client.tile(&remote);
            for (direction, _) in [SOUTH, NORTH] {
                remote.turn(direction);
                client.receive(&remote).await?;
                for _ in 0..3 {
                    client.assert_drawn(&remote, direction, tile, "after a standing turn")?;
                    now += Duration::from_millis(100);
                    client.frame(now)?;
                }
            }

            // A turn in the middle of a step shows only when the step is over.
            remote.step(EAST, 400);
            client.receive(&remote).await?;
            client.frame(now + Duration::from_millis(100))?;
            remote.turn(StepDirection::North);
            client.receive(&remote).await?;
            let facings = [StepDirection::East, StepDirection::North];
            client.assert_slides_then(&remote, facings, tile, now, 400)?;
            now += Duration::from_millis(400);

            // One delta may carry a step and the turn that followed it.
            let tile = client.tile(&remote);
            remote.step(EAST, 400);
            remote.turn(StepDirection::West);
            client.receive(&remote).await?;
            let facings = [StepDirection::East, StepDirection::West];
            client.assert_slides_then(&remote, facings, tile, now, 400)?;
            now += Duration::from_millis(400);
        }
        Ok(())
    }
    run(scenario)
}

#[test]
fn an_adjacent_teleport_snaps_to_the_new_tile() -> TestResult {
    async fn scenario(mut client: Client, remotes: [Remote; 2]) -> TestResult {
        let mut now = Instant::now();
        client.frame(now)?;
        for mut remote in remotes {
            for walking in [false, true] {
                if walking {
                    remote.step(EAST, 400);
                    client.receive(&remote).await?;
                    now += Duration::from_millis(200);
                    client.frame(now)?;
                    let (_, halfway) = remote.drawn(&client.view)?;
                    assert!(!near(halfway, client.tile(&remote)));
                }
                // A step of no duration is a relocation to the next tile.
                remote.step(EAST, 0);
                client.receive(&remote).await?;
                for _ in 0..3 {
                    client.frame(now)?;
                    let when = format!("after a teleport, walking before: {walking}");
                    client.assert_drawn(&remote, EAST.0, client.tile(&remote), &when)?;
                    assert_eq!(
                        client.view.scene().actor_offset(remote.entity.entity),
                        [0.; 2]
                    );
                    now += Duration::from_millis(50);
                }
            }
        }
        Ok(())
    }
    run(scenario)
}
