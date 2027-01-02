//! The Server Log during a fight, as the player reads it.
use crate::play::{Outbox, PlayLink, play_channel};
use oteryn_client_ui::chat::{ConsoleDisplay, NoticeScope};
use oteryn_session::{
    ActorPosition, AppliedDelta, EntityDetail, EntityDisplayName, EntityKind, EntityRef,
    PresentationColor, PresentationEvent, PresentationEventKind, PresentationValue,
    PresentationValueKind, SessionEvent, StepDirection, WorldSpatialEntity,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const PLACE: ActorPosition = ActorPosition { x: 100, y: 100, floor: 7 };
const ME: EntityRef = EntityRef { identity: [1; 16], generation: 1 };
const RAT: EntityRef = EntityRef { identity: [2; 16], generation: 1 };
const ORC: EntityRef = EntityRef { identity: [3; 16], generation: 1 };
const ALLY: EntityRef = EntityRef { identity: [4; 16], generation: 1 };

fn actor(
    entity: EntityRef,
    kind: EntityKind,
    name: &str,
) -> Result<WorldSpatialEntity, Box<dyn std::error::Error>> {
    Ok(WorldSpatialEntity {
        motion: None,
        display_name: Some(EntityDisplayName::new(name).map_err(|error| format!("{error:?}"))?),
        kind,
        entity,
        position: PLACE,
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    })
}

fn everyone() -> Result<Vec<WorldSpatialEntity>, Box<dyn std::error::Error>> {
    Ok(vec![
        actor(ME, EntityKind::Player, "Bart")?,
        actor(RAT, EntityKind::Creature, "Rat")?,
        actor(ORC, EntityKind::Creature, "Orc Berserker")?,
        actor(ALLY, EntityKind::Player, "Ally")?,
    ])
}

fn tell(
    outbox: &Outbox,
    kind: PresentationValueKind,
    attacker: Option<EntityRef>,
    target: EntityRef,
    value: u64,
) {
    outbox.push(vec![SessionEvent::Presentation(AppliedDelta {
        server_sequence: 1,
        base_revision: 1,
        new_revision: 2,
        value: vec![PresentationEvent {
            decision_ordinal: 1,
            emission_ordinal: 1,
            kind: PresentationEventKind::ValueText {
                kind,
                position: PLACE,
                target,
                attacker,
                primary: PresentationValue { value, color: PresentationColor::Red },
                secondary: None,
                perfect_shot: false,
            },
        }],
    })]);
}

fn log(link: &PlayLink) -> Vec<String> {
    let console = link.chat_panel().console;
    console
        .notices
        .scoped_text(
            console.filters,
            ConsoleDisplay { time: false, ..ConsoleDisplay::default() },
            NoticeScope::Combined { loot_tab_open: true },
        )
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_fight_is_told_in_the_server_log() -> TestResult {
    use PresentationValueKind::{DamageDealt, DamageReceived, Experience, Healed};
    let (link, _commands, outbox) = play_channel();
    outbox.chat_initialize(true);
    outbox.own_identity(Some(ME.identity));
    outbox.entities(everyone()?);
    tell(&outbox, DamageReceived, Some(ORC), ME, 5);
    tell(&outbox, DamageReceived, None, ME, 1);
    tell(&outbox, DamageDealt, Some(ME), RAT, 40);
    tell(&outbox, Healed, Some(ME), ME, 12);
    tell(&outbox, Healed, Some(ALLY), ME, 20);
    tell(&outbox, Experience, None, ME, 100);
    assert_eq!(
        log(&link),
        [
            "You lose 5 hitpoints due to an attack by an orc berserker.",
            "You lose 1 hitpoint.",
            "A rat loses 40 hitpoints due to your attack.",
            "You heal yourself for 12 hitpoints.",
            "You were healed by Ally for 20 hitpoints.",
            "You gained 100 experience points.",
        ]
    );
    Ok(())
}

#[test]
fn the_last_hit_names_the_monster_that_has_already_gone() -> TestResult {
    let (link, _commands, outbox) = play_channel();
    outbox.chat_initialize(true);
    outbox.own_identity(Some(ME.identity));
    outbox.entities(everyone()?);
    outbox.entities(vec![actor(ME, EntityKind::Player, "Bart")?]);
    tell(&outbox, PresentationValueKind::DamageDealt, Some(ME), RAT, 7);
    assert_eq!(log(&link), ["A rat loses 7 hitpoints due to your attack."]);
    Ok(())
}

#[test]
fn what_others_do_shows_only_with_its_own_option() -> TestResult {
    let (link, _commands, outbox) = play_channel();
    outbox.chat_initialize(true);
    outbox.own_identity(Some(ME.identity));
    outbox.entities(everyone()?);
    tell(&outbox, PresentationValueKind::DamageOthers, Some(ALLY), RAT, 9);
    assert_eq!(log(&link), Vec::<String>::new());
    crate::play::mailbox::lock(&link.mailbox).chat.console.filters.others_status = true;
    assert_eq!(log(&link), ["A rat loses 9 hitpoints due to an attack by Ally."]);
    Ok(())
}
