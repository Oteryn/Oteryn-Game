//! The access list that "aleta sio", "aleta som" or "aleta grav" opens, from the key or the typed
//! words over the server's answer to the saved list.
use super::*;
use crate::play::{BarAction, SpellAim};
use oteryn_client_ui::chat::Mode;
use oteryn_protocol_oteryn::{
    actor_spell::SpellCastDisposition,
    actor_spell_catalog::{
        CAPABILITY_ACTOR_SPELL_CATALOG_V1, STATE_DOMAIN_ACTOR_SPELL_CATALOG, SpellCatalogEntry,
        encode_catalog,
    },
    actor_spell_v2::{
        CAPABILITY_ACTOR_SPELL_PARAMETERS_V2, COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2,
        HouseEditorList, ParameterSpellCastResult, PrivateSpellEffect, PrivateSpellFeedback,
        SpellHouseEditor, decode_parameter_spell_cast_intent, encode_parameter_spell_cast_result,
    },
    chat,
    house::{
        COMMAND_TYPE_HOUSE_INTENT, HouseAclRead, HouseAclSelector, HouseAclSnapshot, HouseAction,
        HouseDisposition, decode_house_intent_selected, encode_house_acl_read_query,
        encode_house_acl_snapshot, encode_house_result,
    },
};
use oteryn_session::test_support::wire::DomainSnapshot;
use std::num::{NonZeroU32, NonZeroU64};

const MEMBERS: &str = "cyclopedia.houses.members";
const LIST: &str = "cyclopedia.houses.access";
const HINT: &str = "action_bar.hint";
const GUEST: [u8; 16] = [2, 2, 2, 2, 2, 2, 0x72, 2, 0x82, 2, 2, 2, 2, 2, 2, 2];
const FRIEND: [u8; 16] = [3, 3, 3, 3, 3, 3, 0x73, 3, 0x83, 3, 3, 3, 3, 3, 3, 3];
const FRIEND_ID: &str = "03030303-0303-7303-8303-030303030303";
/// The admitted character stands at (100, 100, 7) and looks south.
const AHEAD: HouseAclSelector = HouseAclSelector::Door {
    x: 100,
    y: 101,
    floor: 7,
};
const HERE: HouseAclSelector = HouseAclSelector::Door {
    x: 100,
    y: 100,
    floor: 7,
};

/// How the player casts the spell.
#[derive(Clone, Copy, Debug)]
enum By {
    Typed,
    TextKey,
    SpellKey,
}

fn spell(cast_index: u32, name: &str, words: &str) -> SpellCatalogEntry {
    SpellCatalogEntry {
        cast_index,
        name: name.into(),
        words: words.into(),
        level: 1,
        mana: 0,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: Vec::new(),
        rune_item: None,
        needs_direction: None,
        target_or_direction: None,
    }
}

/// The session with the houses, the chat and the three spells.
fn inside() -> TestResult<Live> {
    let rooms = chat::encode_chat_rooms(chat::ChatRoomSet::default());
    let spells = encode_catalog(&[
        spell(81, "House Door List", "aleta grav"),
        spell(82, "House Guest List", "aleta sio"),
        spell(83, "House Subowner List", "aleta som"),
    ])
    .map_err(|error| format!("{error:?}"))?;
    let domains = [
        (
            chat::STATE_DOMAIN_CHAT,
            chat::SNAPSHOT_TYPE_CHAT_V1,
            rooms.as_slice(),
        ),
        (STATE_DOMAIN_ACTOR_SPELL_CATALOG, 1, spells.as_slice()),
    ]
    .map(|(domain_id, snapshot_type, payload)| DomainSnapshot {
        domain_id,
        revision: 1,
        snapshot_type,
        payload,
    });
    let mut capabilities = CAPABILITIES.to_vec();
    capabilities.extend([
        4,
        chat::CAPABILITY_CHAT_V1,
        CAPABILITY_ACTOR_SPELL_CATALOG_V1,
        CAPABILITY_ACTOR_SPELL_PARAMETERS_V2,
    ]);
    let mut live = Live::new(SIZES[0], &capabilities, &domains)?;
    live.client
        .wait("the houses, the chat and the spells", |app| {
            Live::play(app).is_some_and(|play| {
                play.link.house_panel().model.selected
                    && play.link.chat_panel().selected
                    && play.link.spell_parameters_selected()
                    && !play.link.spell_catalog_panel().catalog.entries().is_empty()
            })
        })?;
    live.client.link()?.house_world(WORLD_TEXT);
    Ok(live)
}

/// Casts the spell and returns the number of command 6380, which carries no parameter.
fn cast(live: &mut Live, by: By, (index, name, words): (u32, &str, &str)) -> TestResult<u64> {
    let link = live.client.link()?;
    match by {
        By::Typed => {
            let drafts = link.chat_panel().console.drafts;
            let sent = link.submit_chat_composer(Mode::Say, words, drafts);
            assert!(sent.is_some_and(|sent| sent.completion.accepted() == Some(true)));
        }
        By::TextKey | By::SpellKey => {
            let action = if matches!(by, By::TextKey) {
                BarAction::Text {
                    text: words.into(),
                    send_automatically: true,
                }
            } else {
                BarAction::Spell {
                    name: name.into(),
                    words: words.into(),
                    aim: SpellAim::Target,
                }
            };
            assert!(link.assign_bar_action(0, action));
            link.cast_spell_slot(NonZeroU32::MIN);
        }
    }
    let (id, payload) = live.request(COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2)?;
    let cast =
        decode_parameter_spell_cast_intent(&payload).map_err(|error| format!("{error:?}"))?;
    assert_eq!((cast.intent.spell.get(), cast.parameter), (index, None));
    Ok(id)
}

/// The server's list of Fibula Village 1 opens the tab at the houses of Thais.
fn listed_by_spell(live: &mut Live, id: u64, list: HouseEditorList, owned: bool) -> TestResult {
    let reply = encode_parameter_spell_cast_result(&ParameterSpellCastResult {
        disposition: SpellCastDisposition::Cast,
        feedback: None,
        editor: Some(SpellHouseEditor {
            editor_id: [0, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1],
            house_key: VILLAGE_1.into(),
            list,
            ownership_revision: NonZeroU64::MIN,
            acl_revision: 4,
            text: "Ada Lovelace".into(),
        }),
    })
    .map_err(|error| format!("{error:?}"))?;
    live.reply(id, CommandStatus::Accepted, &reply)?;
    let id = sale(live, &HouseSaleRequest::catalogue(String::new()))?;
    own_houses(live, id, Vec::new(), false)?;
    // The house is not the first one of the town. The server sorts them by key.
    let rows = [auction(TOWER), rented(VILLAGE_1, owned), auction(VILLAGE_3)];
    let (id, payload) = live.request(COMMAND_TYPE_HOUSE_QUERY)?;
    let wanted = oteryn_client_runtime::house::query(WORLD, THAIS, None)?;
    assert_eq!(payload, wanted.payload);
    // No wait as in `page`: the client asks for the list in the frame that reads the answer.
    let page = encode_house_page(&rows, None, true).map_err(|error| format!("{error:?}"))?;
    live.reply(id, CommandStatus::Accepted, &page)
}

/// The next command asks for this list of Fibula Village 1.
fn asked(live: &mut Live, selector: HouseAclSelector) -> TestResult<u64> {
    let (id, payload) = live.request(COMMAND_TYPE_HOUSE_QUERY)?;
    let read = HouseAclRead {
        house: VILLAGE_1.into(),
        selector,
    };
    let mut query =
        encode_house_acl_read_query(WORLD, THAIS, &read).map_err(|error| format!("{error:?}"))?;
    // The client also asks for the names of the members.
    query.extend([32, 1]);
    assert_eq!(payload, query);
    Ok(id)
}

/// The list as it is now: one guest and no guild.
fn loaded(live: &mut Live, id: u64, revision: u64) -> TestResult {
    let snapshot = encode_house_acl_snapshot(&HouseAclSnapshot {
        member_names: vec!["Ada Lovelace".into()],
        revision,
        members: vec![GUEST],
        guild_selectors: Some(Vec::new()),
    })
    .map_err(|error| format!("{error:?}"))?;
    live.reply(id, CommandStatus::Accepted, &snapshot)?;
    live.reads("Players on this list: 1", window)
}

/// Adds a player to the open list, saves it and returns what the server is asked to change.
fn edited(live: &mut Live) -> TestResult<HouseAction> {
    typed(live, MEMBERS, FRIEND_ID)?;
    press(live, Act::Submit)?;
    let (id, payload) = live.request(COMMAND_TYPE_HOUSE_INTENT)?;
    let intent =
        decode_house_intent_selected(&payload, true).map_err(|error| format!("{error:?}"))?;
    assert_eq!(intent.house, VILLAGE_1);
    let result = encode_house_result(HouseDisposition::Ok, 10);
    live.reply(id, CommandStatus::Accepted, &result)?;
    noticed(live, "The access list has been saved.")?;
    Ok(intent.action)
}

/// The list "aleta sio" or "aleta som" opens is saved as the list it is.
fn members_edited(by: By, subowners: bool, owned: bool) -> TestResult {
    let (spell, list, selector, name) = if subowners {
        (
            (83, "House Subowner List", "aleta som"),
            HouseEditorList::Subowner,
            HouseAclSelector::Subowner,
            "Subowner List",
        )
    } else {
        (
            (82, "House Guest List", "aleta sio"),
            HouseEditorList::Guest,
            HouseAclSelector::Guest,
            "Guest List",
        )
    };
    let mut live = inside()?;
    let id = cast(&mut live, by, spell)?;
    listed_by_spell(&mut live, id, list, owned)?;
    let id = asked(&mut live, selector)?;
    loaded(&mut live, id, 9)?;
    live.reads("Edit House List", window)?;
    live.reads("Fibula Village 1", window)?;
    assert_eq!(chosen(&mut live.client.app, TOWNS), "Thais");
    assert_eq!(chosen(&mut live.client.app, LIST), name);
    assert_eq!(
        edited(&mut live)?,
        HouseAction::Acl {
            names: Vec::new(),
            subowners,
            revision: 9,
            members: vec![FRIEND],
        }
    );
    Ok(())
}

#[test]
fn a_typed_aleta_sio_opens_the_guest_list_to_edit_and_save() -> TestResult {
    scenario(|| members_edited(By::Typed, false, true))
}

/// A subowner may edit the guest list of the house as well.
#[test]
fn a_text_key_with_aleta_sio_opens_the_guest_list_for_a_subowner() -> TestResult {
    scenario(|| members_edited(By::TextKey, false, false))
}

#[test]
fn the_spell_key_of_aleta_som_opens_the_subowner_list_to_edit_and_save() -> TestResult {
    scenario(|| members_edited(By::SpellKey, true, true))
}

/// The spell takes the door in front of the player, or else the one at the player.
fn door_edited(by: By, ahead: bool) -> TestResult {
    let mut live = inside()?;
    let id = cast(&mut live, by, (81, "House Door List", "aleta grav"))?;
    let door = HouseEditorList::Door(NonZeroU32::MIN);
    listed_by_spell(&mut live, id, door, true)?;
    let mut id = asked(&mut live, AHEAD)?;
    if !ahead {
        let refused = encode_house_result(HouseDisposition::Rejected, 0);
        live.reply(id, CommandStatus::Accepted, &refused)?;
        id = asked(&mut live, HERE)?;
        assert_eq!(reads(&mut live.client.app, NOTICE), "");
    }
    loaded(&mut live, id, 9)?;
    let name = if ahead {
        "Door in front of you"
    } else {
        "Door where you stand"
    };
    assert_eq!(chosen(&mut live.client.app, LIST), name);
    let HouseAction::Door {
        x,
        y,
        floor,
        revision,
        members,
        ..
    } = edited(&mut live)?
    else {
        return Err("not a door".into());
    };
    let wanted = (100, if ahead { 101 } else { 100 }, 7, 9);
    assert_eq!((x, y, floor, revision), wanted);
    assert_eq!(members, [FRIEND]);
    Ok(())
}

#[test]
fn a_typed_aleta_grav_opens_the_list_of_the_door_in_front() -> TestResult {
    scenario(|| door_edited(By::Typed, true))
}

#[test]
fn the_spell_key_of_aleta_grav_finds_the_door_the_player_stands_in() -> TestResult {
    scenario(|| door_edited(By::SpellKey, false))
}

#[test]
fn a_refused_house_spell_shows_its_text_and_opens_nothing() -> TestResult {
    scenario(|| {
        for by in [By::Typed, By::TextKey, By::SpellKey] {
            let mut live = inside()?;
            let id = cast(&mut live, by, (82, "House Guest List", "aleta sio"))?;
            let reply = encode_parameter_spell_cast_result(&ParameterSpellCastResult {
                disposition: SpellCastDisposition::Rejected,
                feedback: Some(PrivateSpellFeedback {
                    text: "Sorry, not possible.".into(),
                    effect: PrivateSpellEffect::None,
                }),
                editor: None,
            })
            .map_err(|error| format!("{error:?}"))?;
            live.reply(id, CommandStatus::Rejected, &reply)?;
            live.reads("Sorry, not possible.", |app| named(app, HINT))?;
            assert!(window(&mut live.client.app).is_none());
        }
        Ok(())
    })
}
