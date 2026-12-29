//! The player puts Gift of Life on the bar and sees its cooldown there, over the wire.
use super::player_assignment::show_bar;
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::Live,
};
use oteryn_session::{
    ActorVitals,
    test_support::wire::{DomainSnapshot, actor_spell, item_view},
    wheel_presentation::COMMAND_TYPE_WHEEL_GIFT_OF_LIFE_STATUS as STATUS,
};

fn caption(app: &mut App) -> Option<String> {
    let world = app.world_mut();
    world
        .query::<(&SlotCaption, &Text)>()
        .iter(world)
        .find_map(|(slot, text)| (slot.0 == 0).then(|| text.0.clone()))
}

/// The seconds under the name of the passive.
fn seconds(app: &mut App) -> Option<u64> {
    let caption = caption(app)?;
    let left = caption.strip_prefix("Gift\n")?.strip_suffix(" s")?;
    left.parse().ok()
}

#[test]
fn the_assigned_gift_of_life_shows_the_cooldown_of_the_server_on_its_slot() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let vitals = actor_spell::encode_actor_vitals(&ActorVitals {
                health: 200,
                max_health: 200,
                mana: 40,
                max_mana: 40,
                ..default()
            })
            .map_err(|error| format!("{error:?}"))?;
            let inventory =
                item_view::encode_character_inventory(&item_view::CharacterInventory::default())
                    .map_err(|error| format!("{error:?}"))?;
            let container = item_view::encode_open_container(&item_view::OpenContainer::default())
                .map_err(|error| format!("{error:?}"))?;
            let domains =
                [(3, &vitals), (9, &inventory), (11, &container)].map(|(domain_id, payload)| {
                    DomainSnapshot {
                        domain_id,
                        revision: 1,
                        snapshot_type: 1,
                        payload,
                    }
                });
            let mut live = Live::new(size, &[4, 6, 15, 148], &domains)?;
            let client = &mut live.client;
            show_bar(client.app.world().non_send::<HostOwner>())?;
            let generation = client.app.world().non_send::<HostOwner>().generation();
            client
                .app
                .world_mut()
                .resource_mut::<editor::EditorState>()
                .open_passive(0, generation);
            client.wait("the passive window", |app| {
                button_captioned(app, "Gift of Life").is_some()
            })?;
            client.option_press("Gift of Life", |app| button_captioned(app, "Gift of Life"))?;
            client.option_press("Ok", |app| button_captioned(app, "Ok"))?;
            client.wait("the editor closed", |app| {
                !app.world().resource::<editor::EditorState>().active()
            })?;
            client.wait("the passive on the slot", |app| {
                caption(app).is_some_and(|text| text.starts_with("Gift\n"))
            })?;
            assert_eq!(seconds(&mut client.app), None, "no cooldown is known yet");

            // A click on the slot asks the server.
            client.click("slot 1", |app| slot(app, 0).ok())?;
            client.wait("the question to the server", |app| {
                let tooltips = Live::play(app).map(|play| play.link.spell_slot_tooltips());
                tooltips
                    .and_then(|all| all.into_iter().next())
                    .is_some_and(|tooltip| tooltip.contains("Checking status"))
            })?;
            live.server.command(1, STATUS, &[])?;
            // Stage 3 and the rest of the cooldown in milliseconds.
            let mut answer = vec![3];
            answer.extend_from_slice(&3_600_000_u64.to_le_bytes());
            live.server.accept(1, &answer)?;
            let client = &mut live.client;
            client
                .wait("the cooldown on the slot", |app| seconds(app).is_some())
                .map_err(|error| format!("{error}; {:?}", caption(&mut client.app)))?;
            let left = seconds(&mut client.app).ok_or("the cooldown")?;
            assert!((1..=3600).contains(&left), "{size:?}: {left} s");
            let tooltips = client.link()?.spell_slot_tooltips();
            let shown = tooltips.first().ok_or("slot 1")?;
            assert!(shown.contains("Stage 3 · Cooldown"), "{size:?}: {shown}");
        }
        Ok(())
    })
}
