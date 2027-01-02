use super::*;

#[test]
fn combat_and_logout_commands_end_retries_of_an_accepted_walk()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::{CombatCommand, PlayCommand};
    use oteryn_client_runtime::target_move::WalkDisposition;
    use oteryn_client_ui::battle::Action;

    let target = EntityRef {
        identity: [3; 16],
        generation: 7,
    };
    for expected in [
        PlayCommand::Combat(CombatCommand::Attack(target)),
        PlayCommand::Combat(CombatCommand::Stop),
        PlayCommand::Battle(CombatCommand::Attack(target)),
        PlayCommand::Battle(CombatCommand::Stop),
        PlayCommand::Logout,
    ] {
        let mut view = PlayView::new(TileCoord::new(100, 200), 0, &[])?;
        let (link, mut commands, outbox) = play_channel();
        outbox.target_walk_initialize(true);
        enable_combat(&link);
        super::super::super::mailbox::lock(&outbox.0).battle.rows.push(
            oteryn_session::WorldSpatialEntity {
                entity: target,
                kind: oteryn_session::EntityKind::Creature,
                position: ActorPosition {
                    x: 101,
                    y: 200,
                    floor: 0,
                },
                detail: oteryn_session::EntityDetail::Actor {
                    direction: oteryn_session::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
                motion: None,
                display_name: None,
            },
        );
        view.click(TileCoord::new(104, 200))?;
        assert_eq!(view.tick(&link), Ok(()));
        assert_eq!(commands.try_recv()?, PlayCommand::TargetWalk(GOAL));
        walk_reply(&outbox, WalkDisposition::Accepted);
        assert_eq!(view.tick(&link), Ok(()));
        match &expected {
            PlayCommand::Combat(command) => link.request_combat(*command),
            PlayCommand::Battle(CombatCommand::Attack(target)) => {
                link.battle_request(Action::Attack(*target))
            }
            PlayCommand::Battle(CombatCommand::Stop) => link.battle_request(Action::Stop),
            PlayCommand::Logout => link.request_logout(),
            _ => return Err("unexpected command".into()),
        }
        assert_eq!(commands.try_recv()?, expected);
        let stalled = std::time::Instant::now()
            .checked_sub(oteryn_client_ui::target_move::WALK_STALL)
            .ok_or("clock")?;
        super::super::super::mailbox::lock(&outbox.0)
            .target_walk
            .last_progress = Some(stalled);
        assert_eq!(view.tick(&link), Ok(()));
        assert!(
            commands.try_recv().is_err(),
            "retried walk after {expected:?}"
        );
    }
    Ok(())
}

#[test]
fn a_floor_change_or_teleport_ends_the_click_walk() -> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::target_move::WalkDisposition;
    // The last case is a one-tile relocation, which the server reports with no step time.
    for (moved, relocated) in [
        (ActorPosition { x: 101, y: 200, floor: 1 }, false),
        (ActorPosition { x: 108, y: 200, floor: 0 }, false),
        (ActorPosition { x: 102, y: 200, floor: 0 }, true),
    ] {
        let mut view = PlayView::new(TileCoord::new(100, 200), 0, &[])?;
        let (link, mut commands, outbox) = play_channel();
        outbox.target_walk_initialize(true);
        view.click(TileCoord::new(104, 200))?;
        assert_eq!(view.tick(&link), Ok(()));
        assert_eq!(commands.try_recv()?, PlayCommand::TargetWalk(GOAL));
        walk_reply(&outbox, WalkDisposition::Accepted);
        link.target_walk_follow_up(ActorPosition { x: 101, y: 200, floor: 0 });
        assert_eq!(link.target_walk_state().goal, Some(GOAL), "one step keeps the walk");
        if relocated {
            outbox.hotkey_own_actor(Some(own_stepping(moved.x, 0)));
        }
        link.target_walk_follow_up(moved);
        assert_eq!(link.target_walk_state().goal, None, "{moved:?}");
        // Neither a stall nor a refusal re-requests the old destination.
        super::super::super::mailbox::lock(&outbox.0).target_walk.last_progress =
            std::time::Instant::now().checked_sub(oteryn_client_ui::target_move::WALK_STALL);
        oteryn_client_ui::target_move::no_way(
            &mut super::super::super::mailbox::lock(&outbox.0).target_walk,
        );
        link.target_walk_follow_up(moved);
        assert!(commands.try_recv().is_err(), "{moved:?}");
    }
    Ok(())
}

#[test]
fn t14_user_input_ends_the_click_walk_and_its_retries() -> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::target_move::WalkDisposition;
    let mut view = PlayView::new(TileCoord::new(100, 200), 0, &[])?;
    let (link, mut commands, outbox) = play_channel();
    outbox.target_walk_initialize(true);
    outbox.target_move_initialize(true);
    view.click(TileCoord::new(104, 200))?;
    assert_eq!(view.tick(&link), Ok(()));
    assert_eq!(commands.try_recv()?, PlayCommand::TargetWalk(GOAL));
    walk_reply(&outbox, WalkDisposition::Accepted);
    assert!(view.target_move_input(
        &link,
        &[NormalizedInputEvent::Key {
            code: KeyCode::ESCAPE,
            modifiers: Modifiers::NONE,
            state: ButtonState::Pressed,
            repeat: false,
        }]
    ));
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::ServerMechanic(_)
    ));
    no_way(&outbox, 1);
    assert_eq!(view.tick(&link), Ok(()));
    assert!(commands.try_recv().is_err());
    assert_eq!(link.target_walk_state().goal, None);

    // A manual step ends a walk as well.
    view.click(TileCoord::new(104, 200))?;
    assert_eq!(view.tick(&link), Ok(()));
    assert_eq!(commands.try_recv()?, PlayCommand::TargetWalk(GOAL));
    walk_reply(&outbox, WalkDisposition::Accepted);
    view.arrow(StepDir::North);
    assert_eq!(view.tick(&link), Ok(()));
    assert_eq!(
        link.fixture_step_command(commands.try_recv()?),
        Some(StepDir::North)
    );
    no_way(&outbox, 2);
    assert_eq!(view.tick(&link), Ok(()));
    assert!(commands.try_recv().is_err());
    Ok(())
}

/// A walk that waits for the answer of the last one ends with what the player does next.
#[test]
fn staying_here_or_using_an_item_ends_a_walk_that_waits() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::world_interaction::{Action, Target};
    for stay in [true, false] {
        let mut view = PlayView::new(TileCoord::new(100, 200), 0, &[])?;
        let (link, mut commands, outbox) = play_channel();
        outbox.target_walk_initialize(true);
        view.click(TileCoord::new(104, 200))?;
        assert_eq!(view.tick(&link), Ok(()));
        assert_eq!(commands.try_recv()?, PlayCommand::TargetWalk(GOAL));
        view.click(TileCoord::new(102, 200))?;
        assert!(!view.inputs.is_empty());
        if stay {
            view.click(TileCoord::new(100, 200))?;
            assert!(view.inputs.is_empty());
        } else {
            let mut mailbox = super::super::super::mailbox::lock(&link.mailbox);
            assert!(crate::play::PlayLink::submit_use_with(
                &mut mailbox,
                &link.commands,
                Action::Use,
                Target::Item(oteryn_session::ItemHandle::MIN),
                None,
            ));
            drop(mailbox);
            view.drop_replaced_walks(&link);
            assert!(view.inputs.is_empty());
        }
    }
    Ok(())
}

#[test]
fn an_unanswered_walk_is_told_and_ends() -> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use crate::play::mailbox::logout::unsent::Fate;
    let mut view = PlayView::new(TileCoord::new(100, 200), 0, &[])?;
    let (link, mut commands, outbox) = play_channel();
    outbox.target_walk_initialize(true);
    view.click(TileCoord::new(104, 200))?;
    assert_eq!(view.tick(&link), Ok(()));
    let walk = commands.try_recv()?;
    assert_eq!(walk, PlayCommand::TargetWalk(GOAL));
    outbox.settle_interrupted(walk, true);
    let state = link.target_walk_state();
    assert!(!state.pending);
    assert_eq!(state.goal, None, "a later blocked step would start it again");
    assert_eq!(state.feedback, Some(Fate::Unknown.text()));
    assert_eq!(view.tick(&link), Ok(()));
    assert!(commands.try_recv().is_err());
    Ok(())
}
