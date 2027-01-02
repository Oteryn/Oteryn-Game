//! The requests of two players to look at the own character: Refuse answers the first one,
//! Grant the second one, and closing the window answers nobody.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, scenario},
    game_ui::live_client_tests::batch17_script::{Answer, Played, fault},
};
use oteryn_session::test_support::wire::{DomainSnapshot, item_view};

const COMMAND: u32 = 153;

const fn player(marker: u8) -> EntityRef {
    let mut identity = [marker; 16];
    identity[6] = 0x70;
    identity[8] = 0x80;
    EntityRef {
        identity,
        generation: 1,
    }
}

const FIRST: EntityRef = player(4);
const SECOND: EntityRef = player(5);
const LATE: EntityRef = player(6);

/// The row of this player reads "text name"; nobody of them is in view, so the name is the
/// identity.
fn row(text: &str, target: EntityRef) -> String {
    format!(
        "{text} Unknown player {:04x}",
        u128::from_be_bytes(target.identity) & 0xffff
    )
}

/// `inspection.rs` (`dispatch-items`) lists the waiting players in order and forgets an
/// answered one. The first Grant fails, as for a player who changes the floor just then.
fn answer(
    payload: &[u8],
    waiting: &mut Vec<EntityRef>,
    failed: &mut bool,
) -> Result<Answer, String> {
    let same = |action, target| -> Result<bool, String> {
        let request = encode_request(Request::Permission { action, target }).map_err(fault)?;
        Ok(request == payload)
    };
    let mut reply = Reply::refused(8);
    if same(6, None)? {
        reply.requests.clone_from(waiting);
    } else {
        let mut answered = None;
        for target in waiting.iter().copied() {
            if same(2, Some(target))? && !std::mem::replace(failed, true) {
                return Ok(Answer::accept(
                    encode_reply(&Reply::refused(2)).map_err(fault)?,
                ));
            }
            if same(2, Some(target))? || same(3, Some(target))? {
                answered = Some(target);
            }
        }
        let answered = answered.ok_or("no answer to a waiting player")?;
        waiting.retain(|target| *target != answered);
        // Another player asks meanwhile.
        if answered == SECOND {
            waiting.push(LATE);
        }
    }
    encode_reply(&reply).map(Answer::accept).map_err(fault)
}

fn press(played: &mut Played, what: &str, kind: Kind) -> TestResult {
    played.client.option_press(what, |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &Control)>()
            .iter(world)
            .find_map(|(entity, control)| (control.kind == kind).then_some(entity))
    })
}

/// The next command 153 is this one.
fn permission(played: &mut Played, action: u8, target: Option<EntityRef>) -> TestResult {
    let expected = encode_request(Request::Permission { action, target }).map_err(fault)?;
    assert_eq!(played.sent(COMMAND)?, expected, "action {action}");
    Ok(())
}

#[test]
fn refuse_and_grant_answer_their_own_player_and_closing_answers_nobody() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let inventory =
                item_view::encode_character_inventory(&item_view::CharacterInventory::default())
                    .map_err(fault)?;
            let corpse = item_view::encode_open_container(&item_view::OpenContainer::default())
                .map_err(fault)?;
            let domains = [
                (item_view::STATE_DOMAIN_CHARACTER_INVENTORY, &inventory),
                (item_view::STATE_DOMAIN_OPEN_CONTAINER, &corpse),
            ]
            .map(|(domain_id, payload)| DomainSnapshot {
                domain_id,
                revision: 1,
                snapshot_type: 1,
                payload,
            });
            let mut waiting = vec![FIRST, SECOND];
            let mut failed = false;
            let script = move |_: u32, payload: &[u8]| answer(payload, &mut waiting, &mut failed);
            let mut played = Played::new(size, &[4, 6, 132], &domains, script)?;
            let mut owner = played.client.app.world_mut().non_send_mut::<HostOwner>();
            owner.settings.preferences.toolbar_order = Some(vec!["shell.inspection".into()]);
            played.open("shell.inspection")?;
            press(&mut played, "Requests", Kind::Requests)?;
            permission(&mut played, 6, None)?;
            let request = |target| row("Inspection request from", target);
            played.reads(&request(FIRST))?;
            played.reads(&request(SECOND))?;

            press(&mut played, "Deny / Revoke", Kind::Deny(FIRST))?;
            permission(&mut played, 3, Some(FIRST))?;
            played.texts("only the second request", |texts| {
                !texts.contains(&request(FIRST)) && texts.contains(&request(SECOND))
            })?;

            // An answer that did not go through leaves the request.
            press(&mut played, "Grant", Kind::Grant(SECOND))?;
            permission(&mut played, 2, Some(SECOND))?;
            played.reads("Unavailable")?;
            played.reads(&request(SECOND))?;
            press(&mut played, "Grant", Kind::Grant(SECOND))?;
            permission(&mut played, 2, Some(SECOND))?;
            played.texts("the access of the second player alone", |texts| {
                texts.contains(&row("Inspection access for", SECOND))
                    && !texts.contains(&row("Inspection access for", FIRST))
                    && !texts.contains(&request(SECOND))
            })?;

            press(&mut played, "Requests", Kind::Requests)?;
            permission(&mut played, 6, None)?;
            played.reads(&request(LATE))?;
            press(&mut played, "Close", Kind::Close)?;
            played.client.wait("the closed window", |app| {
                app.world().resource::<State>().widgets.is_none()
            })?;
            for _ in 0..3 {
                played.client.app.update();
            }
            assert!(
                played.unread(COMMAND).is_empty(),
                "the window answered a player on its own"
            );
        }
        Ok(())
    })
}
