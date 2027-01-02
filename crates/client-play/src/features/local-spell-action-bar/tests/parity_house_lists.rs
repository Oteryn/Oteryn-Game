//! "aleta grav", "aleta sio" and "aleta som": the server returns the list for command 6380 only.
use super::*;
use crate::combat_input::PlayCommand;
use crate::play::{BarAction, SpellAim, feature_0049_house::state::SpellList, mailbox::lock};
use oteryn_client_runtime::chat::ChatIntent;
use oteryn_client_ui::chat::Mode;
use oteryn_session::{
    ActorPosition, EntityDetail, EntityKind, EntityRef, SessionEvent, SpellCastDisposition,
    StepDirection, WorldSpatialEntity,
    actor_spell_v2::{
        HouseEditorList, ParameterSpellCastResult, PrivateSpellEffect, PrivateSpellFeedback,
        SpellHouseEditor, decode_parameter_spell_cast_intent,
    },
    spell_catalog::{SpellCatalogEntry, encode_catalog},
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const LISTS: [(u32, &str, &str); 3] = [
    (81, "House Door List", "aleta grav"),
    (82, "House Guest List", "aleta sio"),
    (83, "House Subowner List", "aleta som"),
];
const HOUSE: &str = "oteryn:content.house.fibula_village_1";

fn catalogue() -> Result<Vec<u8>, String> {
    let entries = LISTS.map(|(cast_index, name, words)| SpellCatalogEntry {
        cast_index,
        name: name.into(),
        words: words.into(),
        level: 1,
        mana: 0,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: vec![],
        rune_item: None,
        needs_direction: None,
        target_or_direction: None,
    });
    encode_catalog(&entries).map_err(|error| format!("{error:?}"))
}

/// The spell and its parameter for command 6380, or the text of a chat line.
fn sent(command: PlayCommand) -> Option<Result<(u32, Option<String>), String>> {
    match command {
        PlayCommand::Feature(command) => {
            let cast = decode_parameter_spell_cast_intent(&command.payload).ok()?;
            Some(Ok((cast.intent.spell.get(), cast.parameter)))
        }
        PlayCommand::ChatPublic(ChatIntent::Say { text, .. }) => Some(Err(text)),
        _ => None,
    }
}

#[test]
fn a_typed_text_a_text_key_and_a_spell_key_ask_for_the_house_list() -> TestResult {
    let (link, mut commands, outbox) = play_channel();
    let mut view = view()?;
    outbox.chat_initialize(true);
    outbox.spell_catalog_initialize(true, Some(catalogue()?))?;
    lock(&link.mailbox).bar_actions.parameters_selected = true;
    let mut next = || {
        let all: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok())
            .filter_map(sent)
            .collect();
        all
    };
    let asked = |spell| Ok::<_, String>((spell, None::<String>));
    for (spell, name, words) in LISTS {
        link.chat_text(format!(" {} ", words.to_uppercase()));
        link.chat_request(Mode::Say, "");
        assert_eq!(next(), [asked(spell)], "typed {words}");
        assert!(!lock(&link.mailbox).chat.pending, "no line is on its way");
        for action in [
            BarAction::Text {
                text: words.into(),
                send_automatically: true,
            },
            BarAction::Spell {
                name: name.into(),
                words: words.into(),
                aim: SpellAim::Target,
            },
        ] {
            assert!(link.assign_bar_action(0, action.clone()));
            view.cast(NonZeroU32::MIN);
            view.tick(&link).map_err(|_| "tick")?;
            assert_eq!(next(), [asked(spell)], "{action:?}");
        }
    }
    // Other words stay a chat line, and so does a list whose answer the session cannot read.
    for (selected, text) in [(true, "aleta sio Bob"), (false, "aleta sio")] {
        let mut mailbox = lock(&link.mailbox);
        mailbox.bar_actions.parameters_selected = selected;
        mailbox.chat.pending = false;
        drop(mailbox);
        link.chat_text(text.into());
        link.chat_request(Mode::Say, "");
        assert_eq!(next(), [Err::<(u32, Option<String>), _>(text.to_owned())]);
    }
    Ok(())
}

fn answer(
    disposition: SpellCastDisposition,
    text: &str,
    list: Option<(&str, HouseEditorList)>,
) -> SessionEvent {
    SessionEvent::ParameterSpellCast {
        result: ParameterSpellCastResult {
            disposition,
            feedback: Some(PrivateSpellFeedback {
                text: text.into(),
                effect: PrivateSpellEffect::None,
            }),
            editor: list.map(|(house, list)| SpellHouseEditor {
                editor_id: [0, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1],
                house_key: house.into(),
                list,
                ownership_revision: std::num::NonZeroU64::MIN,
                acl_revision: 4,
                text: "Bob".into(),
            }),
        },
        position: ActorPosition {
            x: 100,
            y: 200,
            floor: 7,
        },
    }
}

#[test]
fn the_answer_names_the_house_its_town_and_the_door_in_front() -> TestResult {
    let (link, _commands, outbox) = play_channel();
    lock(&link.mailbox).properties.house.model.selected = true;
    outbox.hotkey_own_actor(Some(WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: EntityKind::Player,
        entity: EntityRef {
            identity: [5; 16],
            generation: 1,
        },
        position: ActorPosition {
            x: 100,
            y: 200,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::East,
            appearance_ref: 1,
            health_percent: 100,
        },
    }));
    let door = HouseEditorList::Door(NonZeroU32::MIN);
    for (list, number) in [
        (HouseEditorList::Guest, 0),
        (HouseEditorList::Subowner, 1),
        (door, 2),
    ] {
        outbox.push(vec![answer(
            SpellCastDisposition::Cast,
            "",
            Some((HOUSE, list)),
        )]);
        assert_eq!(link.spell_parameter_feedback(), None);
        assert_eq!(
            link.take_house_spell_list(),
            Some(SpellList {
                house: HOUSE.into(),
                town: "oteryn:content.area.city.thais",
                list: number,
                ahead: Some("101 200 7".into()),
                here: "100 200 7".into(),
            })
        );
        assert_eq!(link.take_house_spell_list(), None, "given once");
    }
    // A refusal is text and opens nothing.
    outbox.push(vec![answer(
        SpellCastDisposition::Rejected,
        "Sorry, not possible.",
        None,
    )]);
    assert_eq!(
        link.spell_parameter_feedback().as_deref(),
        Some("Sorry, not possible.")
    );
    assert_eq!(link.take_house_spell_list(), None);
    // A session without the houses still shows the list as text.
    lock(&link.mailbox).properties.house.model.selected = false;
    outbox.push(vec![answer(
        SpellCastDisposition::Cast,
        "",
        Some((HOUSE, HouseEditorList::Guest)),
    )]);
    assert_eq!(
        link.spell_parameter_feedback().as_deref(),
        Some("House guest list\nBob")
    );
    Ok(())
}
