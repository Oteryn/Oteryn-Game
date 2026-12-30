//! The guest, subowner and door lists of an own house.
use super::*;
use bevy::input::{ButtonState, keyboard::Key};
use oteryn_protocol_oteryn::house::{
    COMMAND_TYPE_HOUSE_GUILD_ACL, COMMAND_TYPE_HOUSE_INTENT, HouseAclRead, HouseAclSelector,
    HouseAclSnapshot, HouseAction, HouseDisposition, HouseIntent, decode_house_guild_acl,
    decode_house_intent_selected, encode_house_acl_read_query, encode_house_acl_snapshot,
    encode_house_result,
};

const RANKS: &str = "cyclopedia.houses.ranks";
const LIST: &str = "cyclopedia.houses.access";
/// The admitted character stands here.
const HERE: HouseAclSelector = HouseAclSelector::Door {
    x: 100,
    y: 100,
    floor: 7,
};
const GUEST: [u8; 16] = [2, 2, 2, 2, 2, 2, 0x72, 2, 0x82, 2, 2, 2, 2, 2, 2, 2];

/// The next command asks for this list of the house.
fn asked(live: &mut Live, house: &str, selector: HouseAclSelector) -> TestResult<u64> {
    let (id, payload) = live.request(COMMAND_TYPE_HOUSE_QUERY)?;
    let read = HouseAclRead {
        house: house.into(),
        selector,
    };
    let query =
        encode_house_acl_read_query(WORLD, THAIS, &read).map_err(|error| format!("{error:?}"))?;
    assert_eq!(payload, query);
    Ok(id)
}
fn holds(live: &mut Live, text: &str) -> TestResult {
    live.client.wait(&format!("the list {text}"), |app| {
        named(app, RANKS)
            .and_then(|field| app.world().get::<EditableText>(field))
            .is_some_and(|field| field.value() == text)
    })
}
/// `query_house_acl` (dispatch-house) answers with the current list.
fn loaded(live: &mut Live, id: u64, revision: u64, line: &str) -> TestResult {
    let snapshot = encode_house_acl_snapshot(&HouseAclSnapshot {
        revision,
        members: vec![GUEST],
        guild_selectors: Some(vec![line.into()]),
    })
    .map_err(|error| format!("{error:?}"))?;
    live.reply(id, CommandStatus::Accepted, &snapshot)?;
    holds(live, line)?;
    live.reads("Players on this list: 1", window)
}
fn refuse(live: &mut Live, id: u64) -> TestResult {
    let refused = encode_house_result(HouseDisposition::Rejected, 0);
    live.reply(id, CommandStatus::Accepted, &refused)?;
    live.client
        .wait("the refusal", |app| !reads(app, NOTICE).is_empty())
}
/// The two own houses of Thais, the first one chosen, and its open guest list.
fn guests(size: [u32; 2]) -> TestResult<Live> {
    let mut live = thais(size, &[rented(VILLAGE_1, true), rented(VILLAGE_3, true)])?;
    choose(&mut live, "Fibula Village 1")?;
    press(&mut live, Act::Lists)?;
    let id = asked(&mut live, VILLAGE_1, HouseAclSelector::Guest)?;
    loaded(&mut live, id, 4, "@Explorers")?;
    Ok(live)
}
/// Types these lines over the list.
fn lines(live: &mut Live, lines: [&str; 2]) -> TestResult {
    typed(live, RANKS, lines[0])?;
    let client = &mut live.client;
    client.key(KeyCode::Enter, Key::Enter, ButtonState::Pressed)?;
    client.key(KeyCode::Enter, Key::Enter, ButtonState::Released)?;
    for letter in lines[1].chars() {
        let mut bytes = [0; 4];
        client.type_text(&[(KeyCode::KeyX, &*letter.encode_utf8(&mut bytes))])?;
    }
    holds(live, &lines.join("\n"))
}
/// The next command replaces the list of this revision; the server answers with the disposition
/// and the new revision (`house_intent.rs`, dispatch-house).
fn saved(
    live: &mut Live,
    (house, revision): (&str, u64),
    rules: [&str; 2],
    (disposition, now): (HouseDisposition, u64),
) -> TestResult {
    press(live, Act::Submit)?;
    let (id, payload) = live.request(COMMAND_TYPE_HOUSE_GUILD_ACL)?;
    assert_eq!(
        decode_house_guild_acl(&payload).map_err(|error| format!("{error:?}"))?,
        HouseIntent {
            world: WORLD,
            house: house.into(),
            action: HouseAction::GuildAcl {
                subowners: false,
                revision,
                rules: rules.map(str::to_owned).to_vec(),
                ordered: false,
            },
        }
    );
    let result = encode_house_result(disposition, now);
    live.reply(id, CommandStatus::Accepted, &result)
}
/// Confirms the removal of all players and returns what the client asks the server to change.
fn removed(live: &mut Live) -> TestResult<(String, HouseAction)> {
    press(live, Act::RemovePlayers)?;
    answer(live, "remove all players from this list?", true)?;
    let (_, payload) = live.request(COMMAND_TYPE_HOUSE_INTENT)?;
    // A door carries its guild selectors, which the session has selected.
    let intent =
        decode_house_intent_selected(&payload, true).map_err(|error| format!("{error:?}"))?;
    Ok((intent.house, intent.action))
}

/// `game_textwindow`, the house list window: every line is one entry of the list that is saved.
#[test]
fn the_guest_list_is_saved_with_one_member_per_line() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = guests(size)?;
            let ranks = ["@Explorers", "Officer@Explorers"];
            lines(&mut live, ranks)?;
            saved(&mut live, (VILLAGE_1, 4), ranks, (HouseDisposition::Ok, 5))?;
            noticed(&mut live, "The access list has been saved.")?;
            // The list the server took is read again.
            let id = asked(&mut live, VILLAGE_1, HouseAclSelector::Guest)?;
            loaded(&mut live, id, 5, "@Explorers")?;
        }
        Ok(())
    })
}

#[test]
fn house_list_window_shortcut_save_and_session_cleanup() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = guests(size)?;
            assert_eq!(
                removed(&mut live)?,
                (
                    VILLAGE_1.to_owned(),
                    HouseAction::Acl {
                        subowners: false,
                        revision: 4,
                        members: Vec::new(),
                    }
                )
            );
            live.client
                .app
                .world_mut()
                .non_send_mut::<HostOwner>()
                .close();
            live.client
                .wait("the closed window", |app| window(app).is_none())?;
        }
        Ok(())
    })
}

/// The door is the one the player stands at.
#[test]
fn the_door_list_is_saved_for_the_door_that_was_named() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = guests(size)?;
            pick(&mut live, LIST, "Door where you stand")?;
            let id = asked(&mut live, VILLAGE_1, HERE)?;
            loaded(&mut live, id, 9, "@Keepers")?;
            let (house, action) = match removed(&mut live)? {
                (
                    house,
                    HouseAction::Door {
                        x,
                        y,
                        floor,
                        members,
                        ..
                    },
                ) => (house, (x, y, floor, members)),
                other => return Err(format!("not a door: {other:?}").into()),
            };
            assert_eq!(house, VILLAGE_1);
            assert_eq!(action, (100, 100, 7, Vec::new()));
        }
        Ok(())
    })
}
#[test]
fn a_rank_line_is_saved_with_the_loaded_revision_and_never_with_an_old_one_after_a_reload()
-> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = guests(size)?;
            // The subowner changed the list in between: the server keeps the newer one.
            let ranks = ["@Explorers", "Officer@Explorers"];
            lines(&mut live, ranks)?;
            saved(
                &mut live,
                (VILLAGE_1, 4),
                ranks,
                (HouseDisposition::Conflict, 0),
            )?;
            noticed(
                &mut live,
                "The server refused the action: catalogue changed; refresh before retrying",
            )?;
            press(&mut live, Act::Back)?;
            press(&mut live, Act::Lists)?;
            let id = asked(&mut live, VILLAGE_1, HouseAclSelector::Guest)?;
            loaded(&mut live, id, 6, "Leader@Explorers")?;
            let ranks = ["Leader@Explorers", "Officer@Explorers"];
            lines(&mut live, ranks)?;
            saved(&mut live, (VILLAGE_1, 6), ranks, (HouseDisposition::Ok, 7))?;
        }
        Ok(())
    })
}

/// A line without a guild is named and not sent.
#[test]
fn rejected_house_member_edit_sends_nothing() -> TestResult {
    scenario(|| {
        let mut live = guests(SIZES[0])?;
        lines(&mut live, ["@Explorers", "Officer"])?;
        press(&mut live, Act::Submit)?;
        noticed(
            &mut live,
            "Enter one @Guild or Rank@Guild selector per line",
        )?;
        let ranks = ["@Explorers", "Officer@Explorers"];
        lines(&mut live, ranks)?;
        saved(&mut live, (VILLAGE_1, 4), ranks, (HouseDisposition::Ok, 5))
    })
}

/// Another list replaces what was typed into the one before.
#[test]
fn house_acl_reply_replaces_pending_member_draft() -> TestResult {
    scenario(|| {
        let mut live = guests(SIZES[0])?;
        lines(&mut live, ["@Explorers", "Officer@Explorers"])?;
        pick(&mut live, LIST, "Subowner List")?;
        let id = asked(&mut live, VILLAGE_1, HouseAclSelector::Subowner)?;
        // Nothing can be saved while the list is on its way.
        settle(&mut live);
        assert!(act(&mut live.client.app, Act::Submit).is_none());
        loaded(&mut live, id, 5, "@Keepers")
    })
}

/// The list belongs to the chosen house, whose entrance stays marked.
#[test]
fn house_acl_reply_restores_requested_house_after_map() -> TestResult {
    scenario(|| {
        let mut live = guests(SIZES[0])?;
        live.reads("Fibula Village 1", window)?;
        assert_eq!(removed(&mut live)?.0, VILLAGE_1);
        Ok(())
    })
}

/// A door that is none of the house has no list: the refusal is named, nothing can be saved and
/// the guest list of the same house can be read again.
fn refused_door(read_again: bool) -> TestResult {
    scenario(move || {
        let mut live = guests(SIZES[0])?;
        pick(&mut live, LIST, "Door where you stand")?;
        let id = asked(&mut live, VILLAGE_1, HERE)?;
        refuse(&mut live, id)?;
        settle(&mut live);
        for button in [Act::Submit, Act::RemovePlayers] {
            assert!(act(&mut live.client.app, button).is_none());
        }
        if read_again {
            pick(&mut live, LIST, "Guest List")?;
            let id = asked(&mut live, VILLAGE_1, HouseAclSelector::Guest)?;
            loaded(&mut live, id, 7, "@Explorers")?;
            assert_eq!(removed(&mut live)?.0, VILLAGE_1);
        }
        Ok(())
    })
}
#[test]
fn house_acl_refused_door_read_restores_requested_house_after_map() -> TestResult {
    refused_door(true)
}
#[test]
fn house_acl_refused_door_read_routes_before_map_projection() -> TestResult {
    refused_door(false)
}

/// The answer with the own houses leaves what the player types alone.
#[test]
fn house_acl_reply_preserves_unrelated_draft_and_pending_paste() -> TestResult {
    scenario(|| {
        let mut live = thais(SIZES[0], &[rented(VILLAGE_1, true)])?;
        press(&mut live, Act::Lists)?;
        let id = asked(&mut live, VILLAGE_1, HouseAclSelector::Guest)?;
        loaded(&mut live, id, 4, "@Explorers")?;
        let ranks = ["@Explorers", "Officer@Explorers"];
        lines(&mut live, ranks)?;
        live.client.link()?.house_ownership_open();
        let own_list = sale(&mut live, &HouseSaleRequest::catalogue(String::new()))?;
        own_houses(&mut live, own_list, vec![own(7)], false)?;
        settle(&mut live);
        holds(&mut live, &ranks.join("\n"))?;
        saved(&mut live, (VILLAGE_1, 4), ranks, (HouseDisposition::Ok, 5))
    })
}

/// Names loaded for one house are never saved to another.
#[test]
fn house_access_list_loaded_for_one_house_is_never_saved_to_another() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = guests(size)?;
            press(&mut live, Act::Back)?;
            choose(&mut live, "Fibula Village 3")?;
            press(&mut live, Act::Lists)?;
            let id = asked(&mut live, VILLAGE_3, HouseAclSelector::Guest)?;
            settle(&mut live);
            assert!(act(&mut live.client.app, Act::RemovePlayers).is_none());
            loaded(&mut live, id, 8, "@Keepers")?;
            let (house, action) = removed(&mut live)?;
            assert_eq!(house, VILLAGE_3);
            assert!(matches!(action, HouseAction::Acl { revision: 8, .. }));
        }
        Ok(())
    })
}

/// A refused list load leaves no list that could be saved empty.
#[test]
fn crv10_confirmation_typed_during_a_guest_list_load_is_dropped() -> TestResult {
    scenario(|| {
        for status in [CommandStatus::Rejected, CommandStatus::Accepted] {
            let mut live = thais(SIZES[0], &[rented(VILLAGE_1, true)])?;
            press(&mut live, Act::Lists)?;
            let id = asked(&mut live, VILLAGE_1, HouseAclSelector::Guest)?;
            let payload = if status == CommandStatus::Rejected {
                Vec::new()
            } else {
                encode_house_result(HouseDisposition::Rejected, 0)
            };
            live.reply(id, status, &payload)?;
            live.client
                .wait("the refusal", |app| !reads(app, NOTICE).is_empty())?;
            settle(&mut live);
            for button in [Act::Submit, Act::RemovePlayers] {
                assert!(act(&mut live.client.app, button).is_none());
            }
        }
        Ok(())
    })
}

#[test]
fn house_list_window() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = guests(size)?;
            for text in [
                "Edit House List",
                "House Information",
                "Guilds and ranks, one per line: @Guild or Rank@Guild",
                "Save",
                "Remove Players",
                "Cancel",
            ] {
                live.reads(text, window)?;
            }
            let editor = named(&mut live.client.app, RANKS)
                .and_then(|entity| live.client.app.world().get::<EditableText>(entity))
                .ok_or("the list editor")?;
            assert!(editor.allow_newlines);
        }
        Ok(())
    })
}

#[test]
fn house_list_window_uses_selected_house_name() -> TestResult {
    scenario(|| {
        let mut live = guests(SIZES[0])?;
        let form = live
            .client
            .app
            .world()
            .resource::<HouseWindow>()
            .view
            .ok_or("view")?
            .form;
        let text = texts(live.client.app.world(), form);
        assert!(text.contains("Fibula Village 1") && !text.contains("Fibula Village 3"));
        press(&mut live, Act::Back)
    })
}
