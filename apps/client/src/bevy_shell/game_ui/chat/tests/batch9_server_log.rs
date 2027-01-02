//! Loot, status and look texts in the Server Log and Loot tabs of the whole client.
use super::super::*;
use super::batch9_channels::{open, ready, shows};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::{GameRegions, live_client_tests::Live},
};
use bevy::input::{ButtonState, keyboard::Key};
use commands::Tab;
use oteryn_client_ui::chat::ChannelTab;
use oteryn_session::test_support::wire::{
    DomainSnapshot, attack, chat, entity_names,
    item_look::{self, ItemLookIntent, ItemLookResult, ItemLookSelection, ItemLookTarget},
    world_spatial_entities::EntityRef,
    zones_nologout::{self, PartyLootNotice, STATE_DOMAIN_SERVER_MESSAGES, ServerMessage},
};

const SERVER_LOG: Tab = Tab::Channel(ChannelTab::ServerLog);
const LOOT: Tab = Tab::Channel(ChannelTab::Loot);

pub(super) fn console(size: [u32; 2]) -> TestResult<Live> {
    let rooms = chat::encode_chat_rooms(chat::ChatRoomSet::default());
    let combat = attack::encode_actor_combat_state(&attack::ActorCombatState {
        target: None,
        modes: attack::FightModes::DEFAULT,
        in_fight: false,
    })
    .map_err(|error| format!("{error:?}"))?;
    let mut live = Live::new(
        size,
        &[
            6,
            chat::CAPABILITY_CHAT_V1,
            attack::CAPABILITY_ATTACK_V1,
            28,
            zones_nologout::CAPABILITY_ZONES_NOLOGOUT_V1,
            entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
            zones_nologout::CAPABILITY_PARTY_LOOT_NOTICE_V1,
        ],
        &[
            DomainSnapshot {
                domain_id: attack::STATE_DOMAIN_ACTOR_COMBAT_STATE,
                revision: 1,
                snapshot_type: attack::SNAPSHOT_TYPE_ACTOR_COMBAT_STATE_V1,
                payload: &combat,
            },
            DomainSnapshot {
                domain_id: chat::STATE_DOMAIN_CHAT,
                revision: 0,
                snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
                payload: &rooms,
            },
            DomainSnapshot {
                domain_id: STATE_DOMAIN_SERVER_MESSAGES,
                revision: 0,
                snapshot_type: 1,
                payload: zones_nologout::SERVER_MESSAGES_EMPTY_SNAPSHOT,
            },
        ],
    )?;
    ready(&mut live)?;
    Ok(live)
}

pub(super) fn status(live: &mut Live, base: u64, text: &str) -> TestResult {
    let payload = zones_nologout::encode_server_message(&ServerMessage::StatusText(text.into()))
        .map_err(|error| format!("{error:?}"))?;
    live.server
        .push(STATE_DOMAIN_SERVER_MESSAGES, base, 1, &payload)
}

pub(super) fn party_loot(live: &mut Live, base: u64, text: &str) -> TestResult {
    let payload = zones_nologout::encode_party_loot_notice(&PartyLootNotice {
        text: text.into(),
        tracker: None,
        dropped_tracker_fragments: 0,
    })
    .map_err(|error| format!("{error:?}"))?;
    live.server.push(
        STATE_DOMAIN_SERVER_MESSAGES,
        base,
        zones_nologout::DELTA_TYPE_PARTY_LOOT_NOTICE_V1,
        &payload,
    )
}

/// The battle-list row with this name.
fn battle_row(app: &mut App, name: &str) -> Option<Entity> {
    let world = app.world_mut();
    let captions: Vec<_> = world
        .query::<(Entity, &Text)>()
        .iter(world)
        .filter(|(_, text)| text.0 == name)
        .map(|(entity, _)| entity)
        .collect();
    captions.into_iter().find_map(|mut entity| {
        while world
            .get::<bevy::input_focus::tab_navigation::TabIndex>(entity)
            .is_none()
        {
            entity = world.get::<ChildOf>(entity)?.parent();
        }
        Some(entity)
    })
}

/// Each text in the battle list, and whether its row takes clicks.
fn battle_texts(app: &App) -> Vec<(String, bool)> {
    let world = app.world();
    let Some(regions) = world.get_resource::<GameRegions>() else {
        return Vec::new();
    };
    let mut texts = Vec::new();
    let mut open = vec![(regions.battle, true)];
    while let Some((entity, enabled)) = open.pop() {
        let enabled = enabled && world.get::<bevy::ui::InteractionDisabled>(entity).is_none();
        if let Some(text) = world.get::<Text>(entity) {
            texts.push((text.0.clone(), enabled));
        }
        for child in world.get::<Children>(entity).into_iter().flatten() {
            open.push((*child, enabled));
        }
    }
    texts
}

/// Shift-clicks "Ally" in the battle list; the server answers with this text.
pub(super) fn look(live: &mut Live, text: &str) -> TestResult {
    live.key(KeyCode::ShiftLeft, Key::Shift, ButtonState::Pressed)?;
    let clicked = live
        .client
        .click("the row of Ally", |app| battle_row(app, "Ally"));
    if let Err(error) = clicked {
        let rows = battle_texts(&live.client.app);
        let state = live.client.input_state();
        return Err(format!("{error}: the battle list holds {rows:?}; {state}").into());
    }
    live.key(KeyCode::ShiftLeft, Key::Shift, ButtonState::Released)?;
    let mut identity = [2; 16];
    identity[6] = 0x70;
    identity[8] = 0x80;
    let selection = ItemLookSelection { extended: true };
    let intent = item_look::encode_item_look_intent_for(
        ItemLookIntent {
            target: ItemLookTarget::Creature(EntityRef {
                identity,
                generation: 7,
            }),
        },
        selection,
    )
    .map_err(|error| format!("{error:?}"))?;
    live.server.command(1, 30, &intent)?;
    let answer =
        item_look::encode_item_look_result_for(&ItemLookResult::Text(text.into()), selection)
            .map_err(|error| format!("{error:?}"))?;
    live.server.accept(1, &answer)
}

#[test]
fn status_and_look_texts_are_in_the_server_log_and_party_loot_in_the_loot_tab() -> TestResult {
    const STATUS: &str = "Your depot is full.";
    const LOOK: &str = "You see Ally (Level 100). He is an elite knight.";
    const PARTY: &str = "Loot of a dragon: a dragon ham, 60 gold coins.";
    scenario(|| {
        for size in SIZES {
            let mut live = console(size)?;
            status(&mut live, 0, STATUS)?;
            look(&mut live, LOOK)?;
            party_loot(&mut live, 1, PARTY)?;

            open(&mut live, &LOOT)?;
            live.client.wait("the loot text", |app| shows(app, PARTY))?;
            for text in [STATUS, LOOK] {
                assert!(!shows(&live.client.app, text), "Loot shows {text:?}");
            }

            open(&mut live, &SERVER_LOG)?;
            live.client.wait("the status and look texts", |app| {
                shows(app, STATUS) && shows(app, LOOK)
            })?;
            assert!(!shows(&live.client.app, PARTY));
        }
        Ok(())
    })
}

/// OTClient's `displayMessage` puts a loot text into the Loot tab while that tab is open.
#[test]
fn the_players_own_loot_text_is_in_the_loot_tab() -> TestResult {
    const OWN: &str = "Loot of a rat: 3 gold coins,";
    const REST: &str = "a cheese.";
    const LAST: &str = "Your depot is full.";
    scenario(|| {
        for size in SIZES {
            let mut live = console(size)?;
            status(&mut live, 0, OWN)?;
            status(&mut live, 1, REST)?;
            status(&mut live, 2, LAST)?;
            open(&mut live, &SERVER_LOG)?;
            // The later text is here, so the client has routed the loot text as well.
            live.client.wait("the later text", |app| shows(app, LAST))?;
            for part in [OWN, REST] {
                assert!(!shows(&live.client.app, part), "Server Log shows {part:?}");
            }
            open(&mut live, &LOOT)?;
            live.client
                .wait("the loot text", |app| shows(app, OWN) && shows(app, REST))?;
        }
        Ok(())
    })
}
