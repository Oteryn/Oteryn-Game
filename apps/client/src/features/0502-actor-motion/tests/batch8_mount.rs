//! A player on a mount, from the server's delta to the drawn pixels, standing and in a step.
use super::*;

const MOUNT: u32 = 368;

/// The frames of a look that faces east, each with the cells of the asset files.
type Frames = Vec<Vec<Cell>>;

/// What the client may draw of the mount and of its rider, and of the same player on foot.
struct Pose {
    mount: Frames,
    rider: Frames,
    on_foot: Frames,
    /// How far up `rider` and `on_foot` are moved on the tile.
    raised: [i32; 2],
}

/// Every animation frame of `look_type` that faces east, moved up and to the left by `shift`.
/// A rider has the second depth pattern.
fn frames(
    index: &AppearanceIndex,
    sheets: &mut SpriteSheets,
    look_type: u32,
    moving: bool,
    depth: u32,
    shift: [i32; 2],
) -> Result<Frames, Failure> {
    let look = index
        .outfit_preview(look_type, moving)
        .ok_or("outfit artwork")?;
    assert!(depth < look.pattern_depth, "no pattern for a rider");
    let mut frames = Vec::new();
    for phase in 0..look.phases {
        let row = (phase * look.pattern_depth + depth) * look.pattern_height;
        let at = (row * look.pattern_width + pattern(StepDirection::East)) * look.layers;
        let sprite = *look
            .sprite_ids
            .get(usize::try_from(at)?)
            .ok_or("outfit sprite")?;
        let (width, height) = sheets.layout(sprite)?.cells();
        let mut cells = Vec::new();
        for y in 0..height {
            for x in 0..width {
                cells.push((
                    [
                        (x as i32 + 1 - width as i32) * CELL_SIDE - shift[0],
                        (y as i32 + 1 - height as i32) * CELL_SIDE - shift[1],
                    ],
                    sheets.cell_rgba(sprite, x, y)?,
                ));
            }
        }
        frames.push(cells);
    }
    Ok(frames)
}

fn pose(moving: bool) -> Result<Pose, Failure> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<_, Failure> {
            let (index, mut sheets) = assets()?;
            let own = |look_type| -> Result<[i32; 2], Failure> {
                let look = index
                    .outfit_preview(look_type, moving)
                    .ok_or("outfit artwork")?;
                Ok([look.displacement_x as i32, look.displacement_y as i32])
            };
            // `Creature::internalDraw` moves the mount and its rider by the displacement of the
            // mount; the mount's artwork adds its own once more, the rider's own does not count.
            let (mount, foot) = (own(MOUNT)?, own(MAGE)?);
            Ok(Pose {
                mount: frames(
                    &index,
                    &mut sheets,
                    MOUNT,
                    moving,
                    0,
                    mount.map(|by| 2 * by),
                )?,
                rider: frames(&index, &mut sheets, MAGE, moving, 1, mount)?,
                on_foot: frames(&index, &mut sheets, MAGE, moving, 0, foot)?,
                raised: [mount[1], foot[1]],
            })
        })?
        .join()
        .map_err(|_| "mount artwork thread panicked")?
}

/// The highest row of a frame that shows anything, in pixels from its tile.
fn top(frame: &[Cell]) -> Option<i32> {
    frame
        .iter()
        .flat_map(|([_, top], rgba)| {
            (0..)
                .zip(rgba.as_chunks::<4>().0)
                .filter(|(_, pixel)| pixel[3] != 0)
                .map(move |(index, _): (i32, _)| top + index / CELL_SIDE)
        })
        .min()
}

/// Whether `painted` shows `cells` one right after another.
fn shows(painted: &[Cell], cells: &[Cell]) -> bool {
    painted.windows(cells.len()).any(|run| run == cells)
}

impl Pose {
    /// The rider is drawn over the mount, with the artwork that sits higher than the one on foot.
    fn assert_mounted(&self, painted: &[Cell], when: &str) {
        let mounted = self.mount.iter().any(|mount| {
            self.rider.iter().any(|rider| {
                let both: Vec<Cell> = mount.iter().chain(rider).cloned().collect();
                shows(painted, &both)
            })
        });
        assert!(mounted, "no rider over its mount {when}");
        assert!(
            !self.on_foot.iter().any(|frame| shows(painted, frame)),
            "the player is on foot {when}"
        );
        let highest = |frames: &Frames, raised: i32| {
            let tops = frames.iter().filter_map(|frame| top(frame));
            tops.min().map(|top| top + raised)
        };
        let [rider, on_foot] = self.raised;
        assert!(
            highest(&self.rider, rider) < highest(&self.on_foot, on_foot),
            "the rider is not raised {when}"
        );
    }

    fn assert_on_foot(&self, painted: &[Cell], when: &str) {
        assert!(
            self.on_foot.iter().any(|frame| shows(painted, frame)),
            "the player is not on foot {when}"
        );
        assert!(
            !self.mount.iter().any(|frame| shows(painted, frame)),
            "a mount is there {when}"
        );
    }
}

impl Client {
    /// The cells of the frame in paint order, offset from `place` in unscaled pixels.
    fn batch8_from(&self, place: [f32; 2]) -> Vec<Cell> {
        self.painted()
            .into_iter()
            .map(|(at, rgba)| (self.unscaled(at, place), rgba))
            .collect()
    }
}

#[test]
fn a_mount_is_drawn_under_a_raised_rider_and_walks_with_it() -> TestResult {
    async fn scenario(
        mut client: Client,
        mut mage: Remote,
        [standing, walking]: [Pose; 2],
    ) -> TestResult {
        const STEP_MS: u32 = 400;
        let mut now = Instant::now();
        client.frame(now)?;
        let place = client.tile(&mage);
        standing.assert_on_foot(&client.batch8_from(place), "after the join");

        let motion = mage.entity.motion.unwrap_or_default();
        mage.entity.motion = Some(ActorMotion {
            mount_look_type: MOUNT,
            ..motion
        });
        client.receive(&mage).await?;
        client.frame(now)?;
        standing.assert_mounted(&client.batch8_from(place), "once mounted");

        mage.step(EAST, STEP_MS);
        client.receive(&mage).await?;
        client.frame(now + Duration::from_millis(u64::from(STEP_MS / 2)))?;
        let side = client.view.scene().view().tile_px() as f32;
        let [x, y] = client.tile(&mage);
        let halfway = client.batch8_from([x - side / 2., y]);
        walking.assert_mounted(&halfway, "half way through a step");

        // The legs rest one server beat after the step.
        now += Duration::from_millis(u64::from(STEP_MS + 50));
        client.frame(now)?;
        let arrived = client.batch8_from([x, y]);
        standing.assert_mounted(&arrived, "after the step");

        let motion = mage.entity.motion.unwrap_or_default();
        mage.entity.motion = Some(ActorMotion {
            mount_look_type: 0,
            ..motion
        });
        client.receive(&mage).await?;
        client.frame(now)?;
        standing.assert_on_foot(&client.batch8_from([x, y]), "once dismounted");
        Ok(())
    }
    let poses = [pose(false)?, pose(true)?];
    let setup = Setup {
        palette: &[[255; 3]],
        players: true,
        ..Setup::default()
    };
    run_with(setup, move |client, [_, mage]| {
        scenario(client, mage, poses)
    })
}
