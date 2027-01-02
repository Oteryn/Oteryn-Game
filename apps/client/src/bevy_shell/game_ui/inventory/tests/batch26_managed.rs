//! The content of the second of two containers moved to the managed destinations, over a real
//! session: the preview, the player's answer and what the server makes of it.
use super::*;
use crate::bevy_shell::game_ui::GameModal;
use oteryn_session::{
    container_batch::{CAPABILITY_MANAGED_CONTAINER_MOVE_V1, COMMAND_TYPE_MANAGED_CONTAINER_MOVE},
    quick_loot::CAPABILITY_QUICK_LOOT_V1,
    test_support::wire::CommandStatus,
};

const QUESTION: &str = "Move 9 stacks to managed destinations? Includes nested contents.";

/// Asks for the managed move of the bag; returns the number of the preview command.
fn preview(live: &mut Live) -> TestResult<u64> {
    crate::bevy_shell::game_ui::inventory::bulk_tests::move_nested(&mut live.client.app);
    open_menu(live, 5)?;
    live.client
        .click("Move contents", |app| named(app, "inventory.bulk.open"))?;
    press(live, "Managed destinations")?;
    let (id, payload) = live.request(COMMAND_TYPE_MANAGED_CONTAINER_MOVE)?;
    let wanted = Request::Preview {
        source: BAG.try_into()?,
        recursive: true,
    };
    assert_eq!(payload, wanted.encode());
    Ok(id)
}

/// The dialog's button with this caption; the container windows below it have a Close as well.
pub(in crate::bevy_shell) fn choice(app: &mut App, caption: &str) -> Option<Entity> {
    let world = app.world_mut();
    let captions: Vec<Entity> = world
        .query::<(Entity, &Text, &ComputedNode, &InheritedVisibility)>()
        .iter(world)
        .filter(|(_, text, node, visibility)| {
            text.0 == caption && visibility.get() && node.size().cmpgt(Vec2::ZERO).all()
        })
        .map(|(entity, ..)| entity)
        .collect();
    captions.into_iter().find_map(|text| {
        let button = world.get::<ChildOf>(text)?.parent();
        let mut above = button;
        while world.get::<GameModal>(above).is_none() {
            above = world.get::<ChildOf>(above)?.parent();
        }
        Some(button)
    })
}

fn press(live: &mut Live, caption: &str) -> TestResult {
    live.client.click(caption, |app| choice(app, caption))
}

/// Confirms the preview; returns the number of the confirmation.
fn confirm(live: &mut Live, preview: u64) -> TestResult<u64> {
    live.client.wait(QUESTION, |app| reads(app, QUESTION))?;
    press(live, "Confirm move")?;
    let (id, payload) = live.request(COMMAND_TYPE_MANAGED_CONTAINER_MOVE)?;
    let wanted = Request::Confirm {
        preview: preview.try_into()?,
    };
    assert_eq!(payload, wanted.encode());
    Ok(id)
}

/// The replies are those of the item dispatch's gameplay_transport/managed_container_move.rs,
/// which refuses the confirmation of a quote whose contents have changed.
#[test]
fn a_managed_move_names_the_second_container_and_a_changed_one_needs_a_new_preview() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = join(
                size,
                &[
                    CAPABILITY_QUICK_LOOT_V1,
                    CAPABILITY_MANAGED_CONTAINER_MOVE_V1,
                ],
                vec![
                    window(4, BACKPACK, single(&[11])?)?,
                    window(5, BAG, single(&[21, 22])?)?,
                ],
            )?;
            live.client
                .wait("the items", |app| shown(app, 5) == [21, 22])?;
            let quote = Reply::Preview(9).encode().ok_or("no quote")?;

            let first = preview(&mut live)?;
            live.reply(first, CommandStatus::Accepted, &quote)?;
            live.client.wait(QUESTION, |app| reads(app, QUESTION))?;
            // Another item leaves the bag while the player reads the question.
            live.server.push(
                STATE_DOMAIN_CONTAINER_VIEWS,
                1,
                DELTA_TYPE_CONTAINER_VIEWS_V1,
                &encoded(vec![
                    window(4, BACKPACK, single(&[11])?)?,
                    window(5, BAG, single(&[21])?)?,
                ])?,
            )?;
            live.client
                .wait("the changed bag", |app| shown(app, 5) == [21])?;
            let refused = confirm(&mut live, first)?;
            live.reply(refused, CommandStatus::Rejected, &[])?;
            live.client.wait("the refusal", |app| {
                choice(app, "Close").is_some() && reads(app, "Sorry, not possible.")
            })?;
            assert_eq!(choice(&mut live.client.app, "Confirm move"), None);
            assert_eq!(shown(&mut live.client.app, 5), [21]);
            press(&mut live, "Close")?;

            // The next command is a new preview: the refused quote is never confirmed again, and
            // a cancelled question sends nothing.
            let second = preview(&mut live)?;
            live.reply(second, CommandStatus::Accepted, &quote)?;
            live.client.wait(QUESTION, |app| reads(app, QUESTION))?;
            press(&mut live, "Cancel")?;
            let third = preview(&mut live)?;
            live.reply(third, CommandStatus::Accepted, &quote)?;
            let moved = confirm(&mut live, third)?;
            live.client.wait("the wait for the server", |app| {
                reads(app, "Moving contents…") && !reads(app, "Moved 9 stacks.")
            })?;
            let answer = Reply::Committed(9).encode().ok_or("no answer")?;
            live.reply(moved, CommandStatus::Accepted, &answer)?;
            live.client
                .wait("the moved stacks", |app| reads(app, "Moved 9 stacks."))?;
        }
        Ok(())
    })
}

/// `gameplay.confirm_managed_move` off: the quote is confirmed as it comes, and only once.
#[test]
fn a_managed_move_without_the_question_is_confirmed_at_once() -> TestResult {
    scenario(|| {
        let mut live = join(
            SIZES[0],
            &[
                CAPABILITY_QUICK_LOOT_V1,
                CAPABILITY_MANAGED_CONTAINER_MOVE_V1,
            ],
            vec![
                window(4, BACKPACK, single(&[11])?)?,
                window(5, BAG, single(&[21, 22])?)?,
            ],
        )?;
        live.client
            .app
            .world_mut()
            .non_send_mut::<crate::bevy_shell::owner::HostOwner>()
            .settings
            .preferences
            .gameplay
            .confirm_managed_move = false;
        live.client
            .wait("the items", |app| shown(app, 5) == [21, 22])?;
        let quote = Reply::Preview(9).encode().ok_or("no quote")?;
        let asked = preview(&mut live)?;
        live.reply(asked, CommandStatus::Accepted, &quote)?;
        let (moved, payload) = live.request(COMMAND_TYPE_MANAGED_CONTAINER_MOVE)?;
        let wanted = Request::Confirm {
            preview: asked.try_into()?,
        };
        assert_eq!(payload, wanted.encode());
        live.client.wait("the wait for the server", |app| {
            reads(app, "Moving contents…")
        })?;
        assert!(!reads(&mut live.client.app, QUESTION));
        assert_eq!(choice(&mut live.client.app, "Confirm move"), None);
        let answer = Reply::Committed(9).encode().ok_or("no answer")?;
        live.reply(moved, CommandStatus::Accepted, &answer)?;
        live.client
            .wait("the moved stacks", |app| reads(app, "Moved 9 stacks."))
    })
}
