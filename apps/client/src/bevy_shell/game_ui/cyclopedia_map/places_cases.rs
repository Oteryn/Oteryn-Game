//! The NPCs, the houses and the names of the areas on the map.
use super::*;
use crate::bevy_shell::click_harness::{actor, show_actors};
use oteryn_client_runtime::cyclopedia_map::region_atlas;
use oteryn_protocol_oteryn::house;
use oteryn_session::{EntityKind, EntityRef, WorldSpatialEntity};

const fn known(id: u8) -> EntityRef {
    EntityRef {
        identity: [id; 16],
        generation: 1,
    }
}
fn seen(client: &mut Client, actors: Vec<WorldSpatialEntity>) -> TestResult {
    let world = client.app.world_mut();
    show_actors(&mut world.non_send_mut::<HostOwner>(), actors)
}

/// The mark of the NPCs shows those the player has met, also after they are out of sight.
#[test]
fn the_npc_mark_shows_the_npcs_the_player_has_met() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = tab(size)?;
            let actors = vec![
                actor(EntityKind::Npc, known(21), "Norma", [104, 100]),
                actor(EntityKind::Player, known(22), "Aldo", [106, 100]),
            ];
            seen(&mut client, actors)?;
            client.app.update();
            assert_eq!(flags(&mut client.app), []);
            press(&mut client, Control::Mark(NPC))?;
            let norma = [((104, 100), "Norma".to_owned())];
            client.wait("the NPC", |app| flags(app) == norma)?;
            seen(&mut client, Vec::new())?;
            for _ in 0..3 {
                client.app.update();
            }
            assert_eq!(flags(&mut client.app), norma);
            press(&mut client, Control::Mark(NPC))?;
            client.wait("no marks", |app| flags(app).is_empty())?;
        }
        Ok(())
    })
}

/// The mark of the houses asks for the lists of the towns one after the other.
#[test]
fn the_house_mark_shows_the_houses_of_the_towns() -> TestResult {
    fn asked(client: &mut Client) -> TestResult<FeatureCommand> {
        let outbox = client.outbox.clone();
        client.command("house list", |command| {
            outbox
                .fixture_feature_command(command)
                .filter(|command| command.kind == house::COMMAND_TYPE_HOUSE_QUERY)
        })
    }
    fn town(command: &FeatureCommand) -> TestResult<String> {
        let query =
            house::decode_house_query(&command.payload).map_err(|error| format!("{error:?}"))?;
        Ok(query.town)
    }
    scenario(|| {
        let mut client = tab(SIZES[0])?;
        client.link()?.bevy_house_list_fixture();
        for _ in 0..3 {
            client.app.update();
        }
        press(&mut client, Control::Mark(HOUSE))?;
        let first = asked(&mut client)?;
        assert_eq!(town(&first)?, "oteryn:content.area.city.ab_dendriel");
        let row = house::HouseSummary {
            details: Some(house::HouseDetails {
                name: "Harbour Home".into(),
                size: 20,
                beds: 2,
                entrance: (96, 103, 7),
            }),
            house: "oteryn:house.harbour_home".into(),
            kind: house::HouseKind::PrivateHouse,
            state: 2,
            rent: 25_000,
            revision: 1,
            acl_revision: 1,
            owned: false,
            move_out_ms: None,
            price: 0,
            ends_ms: None,
            own_maximum: None,
        };
        let payload =
            house::encode_house_page(&[row], None, true).map_err(|error| format!("{error:?}"))?;
        let settled = client.outbox.settle_fixture_feature(
            |pending| *pending == first,
            &GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload,
            },
        );
        assert!(settled);
        let home = [((96, 103), "Harbour Home".to_owned())];
        client.wait("the house", |app| flags(app) == home)?;
        let second = asked(&mut client)?;
        assert_eq!(town(&second)?, "oteryn:content.area.city.ankrahmun");
        Ok(())
    })
}

/// With every area on the map, the pointer names the area under it and a click chooses it.
#[test]
fn an_area_on_the_map_has_its_name_and_a_click_chooses_it() -> TestResult {
    fn hint(app: &mut App) -> String {
        named(app, VIEW)
            .and_then(|entity| app.world().get::<HoverText>(entity))
            .map(|text| text.0.clone())
            .unwrap_or_default()
    }
    scenario(|| {
        for size in SIZES {
            let mut client = with(size, |outbox| outbox.bevy_target_walk_selected())?;
            press(&mut client, Control::Areas)?;
            let every = operation(&mut client, 5, 0)?;
            let area = |id, parent, name: &str| region_atlas::Area {
                id,
                parent,
                name: name.into(),
            };
            let page = region_atlas::encode(&region_atlas::Page {
                next: None,
                areas: vec![area(HARBOUR, 0, "Harbour"), area(QUAYS, HARBOUR, "Quays")],
                runs: (90..110)
                    .map(|y| region_atlas::Run {
                        area: QUAYS,
                        x: 90,
                        end: 110,
                        y,
                        floor: 7,
                    })
                    .collect(),
            })
            .map_err(|error| format!("{error:?}"))?;
            answer(&client, &every, page);
            client.wait("the areas", |app| !tints(app).is_empty())?;
            // Beside the cross of the player, which stands in the middle.
            let (_, place) = client.shown("the map", |app| named(app, VIEW))?;
            let point = place.center() + Vec2::splat(12.);
            client.point_at(point)?;
            client.wait("the name of the area", |app| hint(app) == "Harbour - Quays")?;
            client.player_click_at(point)?;
            client.wait("the chosen area", |app| {
                app.world().resource::<State>().subarea == Some(QUAYS)
                    && chosen(app, REGION) == "Harbour"
            })?;
            let mut walked = false;
            while let Ok(command) = client.commands.try_recv() {
                walked |= matches!(command, PlayCommand::TargetWalk(_));
            }
            assert!(!walked, "a click on an area walks nowhere");
        }
        Ok(())
    })
}
