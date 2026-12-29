//! Guild ranks in the guest list of a house, on a real session: a rank line is saved with the
//! revision of the loaded list, and after another player's change only a newer revision goes out.
use super::super::houses::Field;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::{Live, texts},
};
use bevy::{
    input::{ButtonState, keyboard::Key},
    prelude::*,
    text::EditableText,
};
use oteryn_client_runtime::{CommandStatus, house};
use oteryn_protocol_oteryn::house::{
    CAPABILITY_HOUSE_GUILD_ACL_SNAPSHOT_V1, CAPABILITY_HOUSE_GUILD_ACL_V1, CAPABILITY_HOUSE_V1,
    COMMAND_TYPE_HOUSE_GUILD_ACL, COMMAND_TYPE_HOUSE_QUERY, HouseAclRead, HouseAclSelector,
    HouseAclSnapshot, HouseAction, HouseDetails, HouseDisposition, HouseIntent, HouseKind,
    HouseSummary, decode_house_guild_acl, encode_house_acl_read_query, encode_house_acl_snapshot,
    encode_house_page, encode_house_result,
};

const CAPABILITIES: [u32; 3] = [
    CAPABILITY_HOUSE_V1,
    CAPABILITY_HOUSE_GUILD_ACL_V1,
    CAPABILITY_HOUSE_GUILD_ACL_SNAPSHOT_V1,
];
/// The world of the admitted session.
const WORLD: [u8; 16] = [4, 4, 4, 4, 4, 4, 0x70, 4, 0x80, 4, 4, 4, 4, 4, 4, 4];
const WORLD_TEXT: &str = "04040404-0404-7004-8004-040404040404";
const TOWN: &str = "oteryn:content.area.city.thais";
const HOUSE: &str = "oteryn:content.house.fibula_village_3";
const RENTED: u8 = 3;
const ROW: usize = 2;
const CONFIRM: usize = 6;
const GUILDS: usize = 7;

fn field(app: &mut App, wanted: usize) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Field)>()
        .iter(world)
        .find_map(|(entity, field)| (field.0 == wanted).then_some(entity))
}

/// The outermost node of the house window.
fn window(app: &mut App) -> Option<Entity> {
    let mut entity = field(app, 0)?;
    let world = app.world();
    while let Some(parent) = world.get::<ChildOf>(entity) {
        entity = parent.parent();
    }
    Some(entity)
}

fn press(live: &mut Live, caption: &str) -> TestResult {
    live.client
        .option_press(caption, |app| button_captioned(app, caption))
}

fn typed(live: &mut Live, wanted: usize, text: &str) -> TestResult {
    live.client
        .option_type(&format!("field {wanted}"), |app| field(app, wanted), text)
}

/// The guild list holds these lines.
fn holds(live: &mut Live, lines: &[&str]) -> TestResult {
    let text = lines.join("\n");
    live.client.wait(&format!("the guild list {text}"), |app| {
        field(app, GUILDS)
            .and_then(|field| app.world().get::<EditableText>(field))
            .is_some_and(|field| field.value() == text.as_str())
    })
}

/// Types these lines over the guild list, one selector per line.
fn guilds(live: &mut Live, lines: [&str; 2]) -> TestResult {
    typed(live, GUILDS, lines[0])?;
    let client = &mut live.client;
    client.key(KeyCode::Enter, Key::Enter, ButtonState::Pressed)?;
    client.key(KeyCode::Enter, Key::Enter, ButtonState::Released)?;
    for letter in lines[1].chars() {
        let mut bytes = [0; 4];
        client.type_text(&[(KeyCode::KeyX, &*letter.encode_utf8(&mut bytes))])?;
    }
    holds(live, &lines)
}

/// The house window with the player's own house.
fn listed(size: [u32; 2]) -> TestResult<Live> {
    let mut live = Live::new(size, &CAPABILITIES, &[])?;
    let client = &mut live.client;
    client.wait("the houses of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.house_panel().model.selected)
    })?;
    let held = [
        (KeyCode::ControlLeft, Key::Control),
        (KeyCode::ShiftLeft, Key::Shift),
    ];
    for (code, key) in held.clone() {
        client.key(code, key, ButtonState::Pressed)?;
    }
    client.type_text(&[(KeyCode::KeyH, "H")])?;
    for (code, key) in held {
        client.key(code, key, ButtonState::Released)?;
    }
    typed(&mut live, 0, WORLD_TEXT)?;
    typed(&mut live, 1, TOWN)?;
    press(&mut live, "Query")?;
    let (id, payload) = live.request(COMMAND_TYPE_HOUSE_QUERY)?;
    assert_eq!(payload, house::query(WORLD, TOWN, None)?.payload);
    // `HouseOwner::query_houses` (dispatch-house); the house is of
    // `content/houses/houses-00000-00499.json`.
    let row = HouseSummary {
        details: Some(HouseDetails {
            name: "Fibula Village 3".into(),
            size: 54,
            beds: 4,
            entrance: (32_196, 32_438, 7),
        }),
        house: HOUSE.into(),
        kind: HouseKind::PrivateHouse,
        state: RENTED,
        rent: 80_000,
        revision: 1,
        acl_revision: 4,
        owned: true,
        move_out_ms: None,
        price: 0,
        ends_ms: None,
        own_maximum: None,
    };
    let page = encode_house_page(&[row], None, false).map_err(|error| format!("{error:?}"))?;
    live.reply(id, CommandStatus::Accepted, &page)?;
    live.reads(HOUSE, window)?;
    typed(&mut live, ROW, "1")?;
    Ok(live)
}

/// Loads the guest list; `query_house_acl` (dispatch-house) answers with the current one.
fn load(live: &mut Live, revision: u64, selector: &str) -> TestResult {
    press(live, "Load guests")?;
    let (id, payload) = live.request(COMMAND_TYPE_HOUSE_QUERY)?;
    let read = HouseAclRead {
        house: HOUSE.into(),
        selector: HouseAclSelector::Guest,
    };
    let query =
        encode_house_acl_read_query(WORLD, TOWN, &read).map_err(|error| format!("{error:?}"))?;
    assert_eq!(payload, query);
    let snapshot = encode_house_acl_snapshot(&HouseAclSnapshot {
        revision,
        members: Vec::new(),
        guild_selectors: Some(vec![selector.into()]),
    })
    .map_err(|error| format!("{error:?}"))?;
    live.reply(id, CommandStatus::Accepted, &snapshot)?;
    holds(live, &[selector])
}

/// Confirms and saves; the next command replaces the guest list of this revision by these lines.
/// `house_intent.rs` (dispatch-house) answers with this disposition and the new revision.
fn save(
    live: &mut Live,
    revision: u64,
    rules: [&str; 2],
    (disposition, now): (HouseDisposition, u64),
) -> TestResult {
    typed(live, CONFIRM, "CONFIRM")?;
    press(live, "Save guild guests")?;
    let (id, payload) = live.request(COMMAND_TYPE_HOUSE_GUILD_ACL)?;
    assert_eq!(
        decode_house_guild_acl(&payload).map_err(|error| format!("{error:?}"))?,
        HouseIntent {
            world: WORLD,
            house: HOUSE.into(),
            action: HouseAction::GuildAcl {
                subowners: false,
                revision,
                rules: rules.map(str::to_owned).to_vec(),
                ordered: false,
            },
        }
    );
    live.reply(
        id,
        CommandStatus::Accepted,
        &encode_house_result(disposition, now),
    )
}

#[test]
fn a_rank_line_is_saved_with_the_loaded_revision_and_never_with_an_old_one_after_a_reload()
-> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = listed(size)?;
            load(&mut live, 4, "@Explorers")?;

            // A line without a guild is named and not sent.
            guilds(&mut live, ["@Explorers", "Officer"])?;
            typed(&mut live, CONFIRM, "CONFIRM")?;
            press(&mut live, "Save guild guests")?;
            // The hint above the list says the same words, so the answer is their second reading.
            live.client.wait("the refused line named", |app| {
                window(app).is_some_and(|root| {
                    texts(app.world(), root)
                        .matches("Enter one @Guild or Rank@Guild selector per line")
                        .count()
                        == 2
                })
            })?;

            // The subowner changed the list in between: the server keeps the newer one.
            let ranks = ["@Explorers", "Officer@Explorers"];
            guilds(&mut live, ranks)?;
            save(&mut live, 4, ranks, (HouseDisposition::Conflict, 0))?;
            live.reads(
                "The server refused the action: catalogue changed; refresh before retrying",
                window,
            )?;

            load(&mut live, 6, "Leader@Explorers")?;
            let ranks = ["Leader@Explorers", "Officer@Explorers"];
            guilds(&mut live, ranks)?;
            save(&mut live, 6, ranks, (HouseDisposition::Ok, 7))?;
            live.reads("House updated", window)?;

            // The list the server just took is the one the next change starts from.
            let ranks = ["Leader@Explorers", "Member@Explorers"];
            guilds(&mut live, ranks)?;
            save(&mut live, 7, ranks, (HouseDisposition::Ok, 8))?;
        }
        Ok(())
    })
}
