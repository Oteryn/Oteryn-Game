//! The Escape of the survey reaches the game and the interface, as the one of the keyboard does.
use crate::{
    bevy_shell::{
        automation::Controls,
        click_harness::{Client, SIZES, TestResult, actor, scenario, show_actors},
        owner::HostOwner,
    },
    play::PlayLink,
};
use bevy::{ecs::system::RunSystemOnce, prelude::*};
use oteryn_renderer::TileCoord;
use oteryn_session::{CharacterInventory, EntityKind, EntityRef, ItemEntry};

fn escape(client: &mut Client) -> TestResult {
    client
        .app
        .world_mut()
        .run_system_once(|mut owner: NonSendMut<HostOwner>, mut controls: Controls| {
            super::press_escape(&mut owner, &mut controls);
        })
        .map_err(|error| format!("{error:?}"))?;
    client.app.update();
    client.app.update();
    Ok(())
}

fn item(handle: u64, count: u32) -> TestResult<ItemEntry> {
    Ok(ItemEntry {
        appearance_id: 0,
        handle: handle.try_into()?,
        item_definition_ref: 42.try_into()?,
        count: count.try_into()?,
        sub_type: 0,
    })
}

fn aiming(client: &Client) -> TestResult<bool> {
    let owner = client.app.world().non_send::<HostOwner>();
    let play = owner.play.as_ref().ok_or("play")?;
    Ok(play.view.aiming(&play.link))
}

#[test]
fn the_escape_of_the_survey_takes_the_crosshair_away() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], |_, outbox| {
            outbox.bevy_use_with_selected();
            PlayLink::bevy_items_fixture(
                outbox,
                Some(CharacterInventory {
                    main_backpack: Some(item(9, 1)?),
                    entries: vec![item(8, 9)?],
                    equipment: vec![],
                }),
                Some(Default::default()),
                false,
                true,
            );
            Ok(())
        })?;
        let link = client.link()?;
        assert!(link.inventory_select(8.try_into()?) && link.inventory_use_with());
        client.app.update();
        assert!(aiming(&client)?);
        escape(&mut client)?;
        assert!(!aiming(&client)?);
        Ok(())
    })
}

#[test]
fn the_escape_of_the_survey_closes_the_menu_of_the_map() -> TestResult {
    const MONSTER: EntityRef = EntityRef {
        identity: [2; 16],
        generation: 3,
    };
    scenario(|| {
        let mut client = Client::new(SIZES[1], |owner, _| {
            let rat = actor(EntityKind::Creature, MONSTER, "Rat", [101, 100]);
            show_actors(owner, vec![rat])
        })?;
        client.right_click_tile(TileCoord { x: 101, y: 100 })?;
        assert!(!client.menu_rows().is_empty());
        escape(&mut client)?;
        assert!(client.menu_rows().is_empty());
        Ok(())
    })
}
