//! Search and withdrawal by the player's mouse and keyboard over a real session.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::{
        live_client_tests::batch17_script::{Answer, Played, fault},
        market::tests::window_sizes::place,
    },
};
use oteryn_session::stash::{
    self as wire, CAPABILITY_STASH_V1, COMMAND_TYPE_STASH_INTENT, StashAction, StashFilter,
    StashIntent, StashOutcome, StashReply, StashRow,
};

const RINGS: (&str, u8) = ("oteryn:item.tibia.i3048", 21);
const HAMMER: (&str, u8) = ("oteryn:item.tibia.i3305", 22);
const MACE: (&str, u8) = ("oteryn:item.tibia.i3286", 23);

fn row((name, handle): (&str, u8), quantity: u32) -> StashRow {
    StashRow {
        handle: [handle; 16],
        definition_key: name.into(),
        definition_revision: "r1".into(),
        quantity,
        migration_required: false,
        marketable: None,
        stack_maximum: None,
    }
}

fn label((name, _): (&str, u8), quantity: u32) -> String {
    format!("{} × {quantity}", item_facts::key_label(name))
}

/// What the server's search finds an item by.
fn kind_of(key: &str) -> &'static str {
    if key == RINGS.0 { "ring" } else { "club" }
}

/// The server's stash: `execute` and `browse` in the item dispatch's gameplay_transport/stash.rs,
/// encoded by `encode_command_reply` in the dispatch core. The first withdrawal finds no room.
fn stash_server(
    kind: u32,
    payload: &[u8],
    maces: &mut u32,
    refused: &mut bool,
) -> Result<Answer, String> {
    if kind != COMMAND_TYPE_STASH_INTENT {
        return Ok(Answer::reject(Vec::new()));
    }
    let (intent, filter) = wire::decode_stash_query(payload).map_err(fault)?;
    let mut outcome = StashOutcome::Opened;
    let mut transaction = None;
    if let StashAction::Withdraw { row, amount } = intent.action {
        transaction = Some([9; 16]);
        outcome = StashOutcome::NoRoom;
        if std::mem::replace(refused, true) {
            if row != [MACE.1; 16] {
                return Err(format!("withdrawal from {row:?}"));
            }
            outcome = StashOutcome::Committed;
            *maces -= amount;
        }
    }
    let search = filter.map(|filter| filter.search).unwrap_or_default();
    let rows = [row(RINGS, 7), row(HAMMER, 12), row(MACE, *maces)]
        .into_iter()
        .filter(|row| kind_of(&row.definition_key).contains(&search))
        .collect();
    let reply = wire::encode_stash_reply(&StashReply {
        outcome,
        stowed_quantity: 0,
        transaction,
        page: 0,
        has_more: false,
        rows,
    })
    .map_err(fault)?;
    Ok(Answer::accept(reply))
}

fn request(action: StashAction, search: &str) -> TestResult<Vec<u8>> {
    let filter = StashFilter {
        search: search.into(),
        ..StashFilter::default()
    };
    wire::encode_stash_query(StashIntent { page: 0, action }, Some(&filter))
        .map_err(|error| fault(error).into())
}

fn shows(played: &mut Played, item: (&str, u8), quantity: u32) -> TestResult {
    let name = label(item, quantity);
    played.wait(&name, |app| listed(app, &name).is_some())
}

fn field(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<Entity, With<Quantity>>()
        .iter(world)
        .next()
}

/// Takes five maces out of the second row that the search left, as the player types it.
fn withdraw_five(played: &mut Played, maces: u32) -> TestResult {
    let mace = label(MACE, maces);
    played
        .client
        .option_press(&mace, |app| listed(app, &mace))?;
    played.reads("Withdraw Item 3286")?;
    played.reads(&format!("Amount (1–{maces})"))?;
    played.client.option_type("the amount", field, "5")?;
    played.press("Withdraw (Enter)")?;
    // The client first reads the page again to be sure the row is still there.
    assert_eq!(
        played.sent(COMMAND_TYPE_STASH_INTENT)?,
        request(StashAction::Browse, "club")?
    );
    assert_eq!(
        played.sent(COMMAND_TYPE_STASH_INTENT)?,
        request(
            StashAction::Withdraw {
                row: [MACE.1; 16],
                amount: 5
            },
            "club"
        )?
    );
    Ok(())
}

#[test]
fn a_searched_row_gives_the_typed_amount_and_a_full_backpack_keeps_it() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let (mut maces, mut refused) = (30, false);
            let mut played = Played::new(
                size,
                &[6, CAPABILITY_STASH_V1],
                &[],
                move |kind, payload| stash_server(kind, payload, &mut maces, &mut refused),
            )?;
            played.client.press_chord("Ctrl+S")?;
            assert_eq!(
                played.sent(COMMAND_TYPE_STASH_INTENT)?,
                request(StashAction::Browse, "")?
            );
            for (item, quantity) in [(RINGS, 7), (HAMMER, 12), (MACE, 30)] {
                shows(&mut played, item, quantity)?;
            }
            // The pictures stand side by side, 37 pixels from one to the next.
            let app = &mut played.client.app;
            let first = place(app, &label(RINGS, 7))?;
            let second = place(app, &label(HAMMER, 12))?;
            assert!(
                (second.min.x - first.min.x - 37.).abs() <= 1.
                    && (second.min.y - first.min.y).abs() <= 1.
                    && (first.width() - 34.).abs() <= 1.,
                "{first:?} {second:?}"
            );

            played.client.option_type(
                "the search field",
                |app| {
                    let world = app.world_mut();
                    world
                        .query_filtered::<Entity, With<Search>>()
                        .iter(world)
                        .next()
                },
                "club",
            )?;
            // The search goes out by itself once the player stops typing; a slow frame may let
            // the first letters go out before.
            let mut typed = 1;
            loop {
                let sent = played.sent(COMMAND_TYPE_STASH_INTENT)?;
                if sent == request(StashAction::Browse, "club")? {
                    break;
                }
                let earlier = (typed..4).find(|length| {
                    request(StashAction::Browse, &"club"[..*length])
                        .is_ok_and(|request| request == sent)
                });
                typed = earlier.ok_or("a request for another text")? + 1;
            }
            let (mace, rings) = (label(MACE, 30), label(RINGS, 7));
            played.wait("the rings filtered out", |app| {
                listed(app, &mace).is_some() && listed(app, &rings).is_none()
            })?;

            withdraw_five(&mut played, 30)?;
            played.reads("There is not enough room.")?;
            shows(&mut played, MACE, 30)?;

            withdraw_five(&mut played, 30)?;
            shows(&mut played, MACE, 25)?;
            shows(&mut played, HAMMER, 12)?;
            assert!(played.unread(COMMAND_TYPE_STASH_INTENT).is_empty());

            // The cross empties the search, so the server is asked for the whole list again.
            played.press_named("Clear the search")?;
            shows(&mut played, RINGS, 7)?;
        }
        Ok(())
    })
}

/// The field takes digits only, so it refuses a paste with a space and keeps the whole stack.
#[test]
fn a_refused_paste_withdraws_nothing() -> TestResult {
    use crate::bevy_shell::click_harness::player_keys::PlayerKey;
    use bevy::{clipboard::ClipboardRead, text::TextEdit};
    scenario(|| {
        let (mut maces, mut refused) = (30, false);
        let mut played = Played::new(
            SIZES[0],
            &[6, CAPABILITY_STASH_V1],
            &[],
            move |kind, payload| stash_server(kind, payload, &mut maces, &mut refused),
        )?;
        played.client.press_chord("Ctrl+S")?;
        played.sent(COMMAND_TYPE_STASH_INTENT)?;
        shows(&mut played, MACE, 30)?;
        let mace = label(MACE, 30);
        played
            .client
            .option_press(&mace, |app| listed(app, &mace))?;
        played.reads("Withdraw Item 3286")?;
        let app = &mut played.client.app;
        let amount = field(app).ok_or("the amount")?;
        let edit = |app: &mut App, change: fn(&mut EditableText)| -> TestResult {
            let mut text = app.world_mut().get_mut::<EditableText>(amount);
            change(text.as_mut().ok_or("the amount field")?);
            Ok(())
        };
        edit(app, |text| text.queue_edit(TextEdit::SelectAll))?;
        app.update();
        edit(app, |text| {
            text.pending_paste = Some(ClipboardRead::Ready(Ok("2 ".into())));
        })?;
        played.client.player_key(PlayerKey::ENTER)?;
        for _ in 0..3 {
            played.client.app.update();
        }
        assert!(played.unread(COMMAND_TYPE_STASH_INTENT).is_empty());
        assert_eq!(field(&mut played.client.app), Some(amount), "it stays open");
        Ok(())
    })
}
