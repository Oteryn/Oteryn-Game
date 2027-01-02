//! A click farther away than one walk command reaches walks there piece by piece.
use super::*;
use crate::combat_input::PlayCommand;
use oteryn_client_runtime::target_move::WalkDisposition;

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Commands = tokio::sync::mpsc::UnboundedReceiver<PlayCommand>;

struct Walk {
    view: PlayView,
    link: PlayLink,
    commands: Commands,
    outbox: crate::play::Outbox,
    sequence: u64,
}

impl Walk {
    /// The player stands at (100, 200) and has explored `columns` of three rows around it.
    fn new(columns: std::ops::RangeInclusive<i32>) -> Result<Self, BatchError> {
        let (link, commands, outbox) = play_channel();
        outbox.target_move_initialize(true);
        outbox.target_walk_initialize(true);
        let walk = Self {
            view: PlayView::new(TileCoord::new(100, 200), 0, &[])?,
            link,
            commands,
            outbox,
            sequence: 0,
        };
        walk.explore(columns);
        Ok(walk)
    }

    fn explore(&self, columns: std::ops::RangeInclusive<i32>) {
        let mut map = crate::play::feature_local_minimap::state::lock(&self.view.minimap);
        for x in columns {
            for y in 199..=201 {
                map.cells.insert((0, x, y), 24);
            }
        }
    }

    /// The walk targets sent in ten frames; a new search takes some of them.
    fn sent(&mut self) -> Result<Vec<(i32, i32)>, Box<dyn std::error::Error>> {
        for _ in 0..10 {
            self.view
                .tick(&self.link)
                .map_err(|error| format!("{error:?}"))?;
        }
        Ok(std::iter::from_fn(|| self.commands.try_recv().ok())
            .filter_map(|command| match command {
                PlayCommand::TargetWalk(goal) => Some((goal.x, goal.y)),
                _ => None,
            })
            .collect())
    }

    /// Walks tile by tile to `x`; the targets sent on the way.
    fn walk(&mut self, x: i32) -> Result<Vec<(i32, i32)>, Box<dyn std::error::Error>> {
        let mut sent = Vec::new();
        while self.view.own().x != x {
            let own = self.view.own().x;
            self.sequence += 1;
            own_at(&self.outbox, self.sequence, own + (x - own).signum());
            sent.extend(self.sent()?);
            if self.view.own().x == own {
                return Err("the player did not move".into());
            }
        }
        Ok(sent)
    }

    fn answer(&self, disposition: WalkDisposition) {
        walk_reply(&self.outbox, disposition);
    }
}

#[test]
fn a_long_walk_goes_out_in_pieces_before_the_last_one_ends() -> TestResult {
    let mut walk = Walk::new(100..=140)?;
    walk.view.click(TileCoord::new(140, 200))?;
    assert_eq!(walk.sent()?, [(112, 200)]);
    for (before, at, next) in [(109, 110, 122), (119, 120, 132), (129, 130, 140)] {
        walk.answer(WalkDisposition::Accepted);
        assert!(walk.walk(before)?.is_empty(), "too early for {next}");
        assert_eq!(walk.walk(at)?, [(next, 200)]);
    }
    walk.answer(WalkDisposition::Accepted);
    assert!(walk.walk(140)?.is_empty());
    assert!(walk.sent()?.is_empty());
    assert!(walk.view.steps.long_walk.is_none(), "the walk has arrived");
    Ok(())
}

#[test]
fn a_refused_piece_tries_a_nearer_tile_then_another_way_then_ends() -> TestResult {
    let mut walk = Walk::new(100..=140)?;
    walk.view.click(TileCoord::new(140, 200))?;
    assert_eq!(walk.sent()?, [(112, 200)]);
    walk.answer(WalkDisposition::NoPath);
    assert_eq!(walk.sent()?, [(106, 200)], "a nearer tile of the way");
    walk.answer(WalkDisposition::NoPath);
    let around = walk.sent()?;
    assert!(
        matches!(around.as_slice(), [(112, 199 | 201)]),
        "another way: {around:?}"
    );
    walk.answer(WalkDisposition::NoPath);
    assert!(walk.sent()?.is_empty());
    assert_eq!(
        walk.view.target_walk_feedback(),
        Some("No path to that tile")
    );
    assert!(walk.view.steps.long_walk.is_none());
    let shown = crate::play::feature_local_minimap::state::lock(&walk.view.minimap)
        .feedback
        .clone();
    assert_eq!(shown, "There is no way.");
    Ok(())
}

#[test]
fn a_key_ends_the_long_walk() -> TestResult {
    for code in [KeyCode::ARROW_UP, KeyCode::ESCAPE] {
        let mut walk = Walk::new(100..=140)?;
        walk.view.click(TileCoord::new(140, 200))?;
        assert_eq!(walk.sent()?, [(112, 200)]);
        walk.answer(WalkDisposition::Accepted);
        assert!(walk.walk(105)?.is_empty());
        walk.view.target_move_input(
            &walk.link,
            &[NormalizedInputEvent::Key {
                code,
                modifiers: Modifiers::NONE,
                state: ButtonState::Pressed,
                repeat: false,
            }],
        );
        assert!(walk.walk(112)?.is_empty(), "{code:?}");
        assert!(walk.sent()?.is_empty(), "{code:?}");
    }
    Ok(())
}

#[test]
fn a_new_click_replaces_the_long_walk() -> TestResult {
    let mut walk = Walk::new(60..=140)?;
    walk.view.click(TileCoord::new(140, 200))?;
    assert_eq!(walk.sent()?, [(112, 200)]);
    walk.answer(WalkDisposition::Accepted);
    // Another long walk.
    walk.view.click(TileCoord::new(70, 200))?;
    assert_eq!(walk.sent()?, [(88, 200)]);
    walk.answer(WalkDisposition::Accepted);
    assert_eq!(walk.walk(90)?, [(78, 200)]);
    walk.answer(WalkDisposition::Accepted);
    // A near tile takes one command, and nothing follows it.
    walk.view.click(TileCoord::new(95, 200))?;
    assert_eq!(walk.sent()?, [(95, 200)]);
    walk.answer(WalkDisposition::Accepted);
    assert!(walk.walk(95)?.is_empty());
    assert!(walk.sent()?.is_empty());
    Ok(())
}

#[test]
fn an_unexplored_target_walks_as_far_as_the_ground_is_explored() -> TestResult {
    let mut walk = Walk::new(100..=105)?;
    walk.view.click(TileCoord::new(130, 200))?;
    assert_eq!(walk.sent()?, [(105, 200)]);
    walk.answer(WalkDisposition::Accepted);
    assert!(walk.walk(104)?.is_empty());
    // On the way the player sees more of the ground.
    walk.explore(106..=110);
    assert_eq!(walk.walk(105)?, [(110, 200)]);
    walk.answer(WalkDisposition::Accepted);
    assert!(walk.walk(110)?.is_empty());
    assert_eq!(
        walk.view.target_walk_feedback(),
        Some("No path to that tile"),
        "nothing more was explored"
    );
    // More than fifty unexplored tiles in a row are no way at all.
    walk.view.click(TileCoord::new(170, 200))?;
    for _ in 0..10 {
        assert!(walk.sent()?.is_empty());
    }
    assert!(walk.view.steps.long_walk.is_none());
    Ok(())
}

#[test]
fn a_long_walk_goes_around_tiles_that_cannot_be_walked_on() -> TestResult {
    let mut walk = Walk::new(100..=140)?;
    {
        // A mountain in two of the three rows.
        let mut map = crate::play::feature_local_minimap::state::lock(&walk.view.minimap);
        map.cells.insert((0, 112, 200), 86);
        map.cells.insert((0, 112, 199), 86);
    }
    walk.view.click(TileCoord::new(140, 200))?;
    assert_eq!(walk.sent()?, [(112, 201)]);
    Ok(())
}

/// The search for the way of a far click takes several frames; an attack meanwhile ends it.
#[test]
fn an_attack_ends_a_long_walk_that_still_looks_for_its_way() -> TestResult {
    let mut walk = Walk::new(100..=140)?;
    let attack = crate::combat_input::CombatCommand::Attack(oteryn_session::EntityRef {
        identity: [4; 16],
        generation: 8,
    });
    walk.view.click(TileCoord::new(140, 200))?;
    walk.link.request_combat(attack);
    assert_eq!(walk.sent()?, [], "the walk went out after the attack");
    assert!(walk.view.steps.long_walk.is_none());
    // The next click walks again.
    walk.view.click(TileCoord::new(140, 200))?;
    assert_eq!(walk.sent()?, [(112, 200)]);
    Ok(())
}

#[test]
fn a_new_click_is_asked_for_instead_of_the_blocked_old_one() -> TestResult {
    let mut walk = Walk::new(100..=140)?;
    walk.view.click(TileCoord::new(104, 200))?;
    assert_eq!(walk.sent()?, [(104, 200)]);
    walk.answer(WalkDisposition::Accepted);
    oteryn_client_ui::target_move::no_way(
        &mut crate::play::mailbox::lock(&walk.outbox.0).target_walk,
    );
    walk.view.click(TileCoord::new(100, 203))?;
    assert_eq!(walk.sent()?, [(100, 203)]);
    walk.answer(WalkDisposition::Accepted);
    // The same for a click that first needs a search.
    oteryn_client_ui::target_move::no_way(
        &mut crate::play::mailbox::lock(&walk.outbox.0).target_walk,
    );
    walk.view.click(TileCoord::new(140, 200))?;
    assert_eq!(walk.sent()?, [(112, 200)]);
    Ok(())
}

/// The own actor at `x`, two steps on, with the step time the server gives for a walk.
fn two_steps(x: i32, revision: u64, ms: u32) -> crate::play::Pushed {
    let mut own = own_stepping(x, ms);
    if let Some(motion) = own.motion.as_mut() {
        motion.translation_revision = revision;
    }
    crate::play::Pushed {
        own: Some(own.position),
        appearances: Some(vec![oteryn_session::VisibleAppearance {
            entity: own,
            look: None,
            light: None,
            forge_stacks: None,
        }]),
        ..Default::default()
    }
}

#[test]
fn two_steps_in_one_update_keep_the_long_walk_and_a_teleport_ends_it() -> TestResult {
    for (ms, goes_on) in [(200, true), (0, false)] {
        let mut walk = Walk::new(100..=140)?;
        walk.view
            .set_own_identity(own_stepping(100, 0).entity.identity);
        walk.view.apply_pushed(&two_steps(100, 1, 200))?;
        walk.view.click(TileCoord::new(140, 200))?;
        assert_eq!(walk.sent()?, [(112, 200)]);
        walk.view.apply_pushed(&two_steps(102, 2, ms))?;
        assert_eq!(walk.view.own(), TileCoord::new(102, 200));
        assert_eq!(walk.view.steps.long_walk.is_some(), goes_on, "{ms} ms");
    }
    Ok(())
}

/// The refusal of the logout can come before the next frame.
#[test]
fn a_logout_ends_a_long_walk_that_still_looks_for_its_way() -> TestResult {
    let mut walk = Walk::new(100..=140)?;
    walk.view.click(TileCoord::new(140, 200))?;
    assert!(walk.view.steps.long_walk.is_some());
    walk.view.logout(&walk.link);
    walk.outbox
        .logout_refused(Some(oteryn_session::LogoutResult::Busy));
    assert_eq!(walk.sent()?, []);
    assert!(walk.view.steps.long_walk.is_none());
    Ok(())
}
