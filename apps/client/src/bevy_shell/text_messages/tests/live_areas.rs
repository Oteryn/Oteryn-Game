//! Server messages and a look answer on the screen of the whole client: place, colour, time.
use super::super::*;
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
    game_ui::live_client_tests::Live,
};
use bevy::{
    input::{ButtonState, keyboard::Key},
    time::TimeUpdateStrategy,
};
use oteryn_session::test_support::wire::{
    DomainSnapshot, attack, entity_names,
    item_look::{self, ItemLookIntent, ItemLookResult, ItemLookSelection, ItemLookTarget},
    world_spatial_entities::EntityRef,
    zones_nologout::{self, STATE_DOMAIN_SERVER_MESSAGES},
};

// OTClient's TextColors white, red and green.
const WHITE: Color = Color::srgb_u8(255, 255, 255);
const RED: Color = Color::srgb_u8(245, 94, 94);
const GREEN: Color = Color::srgb_u8(0, 235, 0);

fn message(app: &mut App, area: Area) -> Option<(Entity, String, Color)> {
    let world = app.world_mut();
    world
        .query::<(Entity, &ScreenArea, &Text, &TextColor)>()
        .iter(world)
        .find_map(|(entity, slot, text, colour)| {
            (slot.0 == area).then(|| (entity, text.0.clone(), colour.0))
        })
}

fn shows(app: &mut App, area: Area, text: &str) -> bool {
    message(app, area).is_some_and(|(_, shown, _)| shown == text)
}

/// OTClient's `calculateVisibleTime`: 50 ms for each byte, at least four seconds.
fn visible(text: &str) -> TestResult<Duration> {
    Ok(Duration::from_millis(
        (u64::try_from(text.len())? * 50).max(4000),
    ))
}

/// From now on time passes only when the test says so. What the start of the game showed is gone.
fn hold_time(client: &mut Client) {
    client.app.update();
    pass(client, Duration::from_secs(10));
}

fn pass(client: &mut Client, time: Duration) {
    client
        .app
        .insert_resource(TimeUpdateStrategy::ManualDuration(time));
    client.app.update();
    client
        .app
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
}

/// The message is in its area alone, in this colour, and leaves after its reading time.
fn lasts(live: &mut Live, area: Area, text: &str, colour: Color) -> TestResult {
    let client = &mut live.client;
    client.wait(&format!("the message {text:?}"), |app| {
        shows(app, area, text)
    })?;
    for other in Area::ALL {
        let expected = if other == area { text } else { "" };
        let (_, shown, _) = message(&mut client.app, other).ok_or("message area")?;
        assert_eq!(shown, expected);
    }
    assert_eq!(
        message(&mut client.app, area).map(|(_, _, colour)| colour),
        Some(colour)
    );
    let millisecond = Duration::from_millis(1);
    pass(client, visible(text)? - millisecond);
    assert!(shows(&mut client.app, area, text), "{text:?} left early");
    pass(client, millisecond);
    assert!(shows(&mut client.app, area, ""), "{text:?} stayed");
    Ok(())
}

/// The laid out text and the game map it is drawn over.
fn laid_out(client: &mut Client, area: Area) -> TestResult<(Rect, Rect)> {
    let (entity, _) = client.shown("the message", |app| {
        message(app, area).map(|(entity, _, _)| entity)
    })?;
    let world = client.app.world();
    let rect = |entity| {
        let node = world.get::<ComputedNode>(entity)?;
        let centre = world.get::<UiGlobalTransform>(entity)?.translation;
        Some(Rect::from_center_size(centre, node.size()))
    };
    assert_eq!(
        world.get::<TextLayout>(entity).map(|layout| layout.justify),
        Some(Justify::Center)
    );
    let map = rect(world.resource::<GameRegions>().world).ok_or("game map")?;
    let text = rect(entity).ok_or("message place")?;
    assert!(
        (text.center().x - map.center().x).abs() <= 1.,
        "{text:?} is not in the middle of {map:?}"
    );
    assert!(map.contains(text.min) && map.contains(text.max));
    Ok((text, map))
}

fn with_server_messages(size: [u32; 2]) -> TestResult<Live> {
    let mut live = Live::new(
        size,
        &[6, zones_nologout::CAPABILITY_ZONES_NOLOGOUT_V1],
        &[DomainSnapshot {
            domain_id: STATE_DOMAIN_SERVER_MESSAGES,
            revision: 0,
            snapshot_type: 1,
            payload: zones_nologout::SERVER_MESSAGES_EMPTY_SNAPSHOT,
        }],
    )?;
    hold_time(&mut live.client);
    Ok(live)
}

fn send(live: &mut Live, base: u64, message: &ServerMessage) -> TestResult {
    let payload =
        zones_nologout::encode_server_message(message).map_err(|error| format!("{error:?}"))?;
    live.server
        .push(STATE_DOMAIN_SERVER_MESSAGES, base, 1, &payload)
}

#[test]
fn server_messages_use_their_own_place_colour_and_time() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = with_server_messages(size)?;
            let long = "The server is saving the game.".repeat(5);
            let messages = [
                (
                    ServerMessage::StatusText("Your depot is full.".into()),
                    Area::Bottom,
                    WHITE,
                ),
                (
                    ServerMessage::Warning("Orcs are attacking the town!".into()),
                    Area::Center,
                    RED,
                ),
                (
                    ServerMessage::Advance("You advanced from level 8 to level 9.".into()),
                    Area::Top,
                    WHITE,
                ),
                (ServerMessage::StatusText(long), Area::Bottom, WHITE),
            ];
            for (base, (value, area, colour)) in (0_u64..).zip(&messages) {
                let (ServerMessage::StatusText(text)
                | ServerMessage::Warning(text)
                | ServerMessage::Advance(text)) = value
                else {
                    return Err("a text message".into());
                };
                send(&mut live, base, value)?;
                live.client.wait(&format!("the message {text:?}"), |app| {
                    shows(app, *area, text)
                })?;
                let (place, map) = laid_out(&mut live.client, *area)?;
                match area {
                    // OTClient's status line touches the bottom of the map; a warning is
                    // the lowest of the three labels around its middle.
                    Area::Bottom => assert!(
                        map.max.y - place.max.y < map.height() / 20.
                            && place.min.y > map.center().y
                    ),
                    Area::Center => assert!(place.min.y > map.center().y),
                    _ => {}
                }
                lasts(&mut live, *area, text, *colour)?;
            }
        }
        Ok(())
    })
}

/// OTClient stacks look, advance and warning, in this order, around the middle of the map.
#[test]
fn an_advance_is_between_the_look_text_and_the_warning() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = with_server_messages(size)?;
            send(
                &mut live,
                0,
                &ServerMessage::Advance("You advanced.".into()),
            )?;
            send(&mut live, 1, &ServerMessage::Warning("Orcs!".into()))?;
            live.client.wait("both messages", |app| {
                shows(app, Area::Top, "You advanced.") && shows(app, Area::Center, "Orcs!")
            })?;
            let (advance, _) = laid_out(&mut live.client, Area::Top)?;
            let (warning, _) = laid_out(&mut live.client, Area::Center)?;
            let (look, _) = message(&mut live.client.app, Area::Look)
                .map(|(entity, text, _)| (entity, text))
                .ok_or("look area")?;
            let look = live
                .client
                .app
                .world()
                .get::<UiGlobalTransform>(look)
                .ok_or("look place")?
                .translation;
            assert!(
                look.y < advance.center().y && advance.center().y < warning.center().y,
                "look {look:?}, advance {advance:?}, warning {warning:?}"
            );
        }
        Ok(())
    })
}

/// The battle-list row with this name.
fn row(app: &mut App, name: &str) -> Option<Entity> {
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

#[test]
fn a_shift_click_on_a_battle_row_shows_the_look_text_in_green() -> TestResult {
    scenario(|| {
        for size in SIZES {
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
                    attack::CAPABILITY_ATTACK_V1,
                    28,
                    entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
                ],
                &[DomainSnapshot {
                    domain_id: attack::STATE_DOMAIN_ACTOR_COMBAT_STATE,
                    revision: 1,
                    snapshot_type: attack::SNAPSHOT_TYPE_ACTOR_COMBAT_STATE_V1,
                    payload: &combat,
                }],
            )?;
            hold_time(&mut live.client);

            live.key(KeyCode::ShiftLeft, Key::Shift, ButtonState::Pressed)?;
            live.client
                .click("the row of Ally", |app| row(app, "Ally"))?;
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

            let text = "You see Ally (Level 100). He is an elite knight. \
                He is Leader of the Red Rose, which has 12 members, 3 of them online.";
            let answer = item_look::encode_item_look_result_for(
                &ItemLookResult::Text(text.into()),
                selection,
            )
            .map_err(|error| format!("{error:?}"))?;
            live.server.accept(1, &answer)?;
            live.client
                .wait("the look text", |app| shows(app, Area::Look, text))?;
            let (place, map) = laid_out(&mut live.client, Area::Look)?;
            // OTClient's look text is the upper of the three labels around the middle.
            assert!(place.min.y < map.center().y && place.max.y > map.min.y + map.height() / 4.);
            lasts(&mut live, Area::Look, text, GREEN)?;
        }
        Ok(())
    })
}
