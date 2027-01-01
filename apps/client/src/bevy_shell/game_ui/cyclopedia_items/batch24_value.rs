//! A category filter and an own value of the item list, in the whole client.
use super::*;
use crate::bevy_shell::game_ui::analyser;
use oteryn_client_ui::analyser::Tool;
use oteryn_session::{
    AppliedDelta, GatedCommandResult, SessionEvent,
    analyser_catalogue::{ItemInfo, encode_reply},
    analyser_transport::{AnalyserFact, AnalyserItemCount},
};
use std::num::{NonZeroU16, NonZeroU32};

/// Two swords and 77 gold lie in the loot analyser, which knows that the sword is no coin.
fn loot_two_swords(client: &mut Client) -> TestResult {
    client
        .outbox
        .push(vec![SessionEvent::AnalyserFacts(AppliedDelta {
            server_sequence: 1,
            base_revision: 1,
            new_revision: 2,
            value: vec![AnalyserFact::KillLoot {
                race: None,
                corpse_items: vec![AnalyserItemCount {
                    item_type: NonZeroU32::new(SWORD).ok_or("item")?,
                    count: NonZeroU16::new(2).ok_or("count")?,
                }],
                gold: 77,
            }],
        })]);
    analyser::open(client.app.world().non_send::<HostOwner>(), Tool::Loot);
    client.command("item names", |command| match command {
        PlayCommand::Feature(command) if command.kind == 734 => Some(()),
        _ => None,
    })?;
    client
        .outbox
        .analyser_catalogue_result(&GatedCommandResult {
            command_id: 1,
            server_sequence: 2,
            status: oteryn_session::CommandStatus::Accepted,
            payload: encode_reply(&[ItemInfo {
                item_type: SWORD,
                name: "Crystal sword".into(),
                coin_worth: 0,
            }])?,
        });
    client.wait("the loot without a price", |app| {
        visible(app).contains("Valued loot: 77 ")
    })
}

#[test]
fn a_category_filters_the_items_and_an_own_value_counts_in_the_loot() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = game(size)?;
            loot_two_swords(&mut client)?;
            show_tab(&mut client)?;
            client.click("Armors", |app| row(app, "Armors"))?;
            assert_eq!(request(&mut client, "armors")?, browse(0, 1, "")?);
            page(&client, all_items().drain(..1).collect())?;
            client.wait("only the armor", |app| {
                row(app, "Plate armor").is_some() && row(app, "Crystal sword").is_none()
            })?;

            client.click("Swords", |app| row(app, "Swords"))?;
            assert_eq!(request(&mut client, "swords")?, browse(0, 2, "")?);
            respond(&client, CommandStatus::Rejected, Vec::new())?;
            client.wait("the refusal and the list before it", |app| {
                reads(app, NOTICE) == "Inspection refused or invalid reply; try again"
                    && row(app, "Plate armor").is_some()
            })?;

            client.click("Swords", |app| row(app, "Swords"))?;
            assert_eq!(request(&mut client, "swords")?, browse(0, 2, "")?);
            page(&client, all_items().split_off(1))?;
            client.wait("only the swords", |app| {
                row(app, "Crystal sword").is_some() && row(app, "Plate armor").is_none()
            })?;
            choose_sword(&mut client, Some(0))?;
            client.option_type("own value", |app| named(app, OWN), "250")?;
            client.wait("the own value here and in the loot analyser", |app| {
                // 77 gold and two swords of 250.
                reads(app, RESULT) == "250" && visible(app).contains("Valued loot: 577 ")
            })?;
            client.wait("the grey mark of a value from 50 to 999", |app| {
                let grey = Color::srgb_u8(170, 170, 170);
                let world = app.world_mut();
                let framed = (world.query::<&Outline>().iter(world))
                    .any(|outline| outline.color == grey && outline.width == px(1.));
                named(app, RESULT)
                    .and_then(|entity| app.world().get::<TextColor>(entity))
                    .is_some_and(|color| color.0 == grey && framed)
            })?;
        }
        Ok(())
    })
}

/// `items.lua` keeps the chosen price source of each item from one login to the next.
#[test]
fn the_price_source_of_an_earlier_login_is_chosen_on_the_page() -> TestResult {
    scenario(|| {
        let mut client = swords(SIZES[0])?;
        let mut prices = serde_json::Map::new();
        prices.insert(SWORD.to_string(), serde_json::json!(["Market", 19]));
        client
            .link()?
            .analyser_restore_settings(serde_json::json!({ "loot_prices": prices }));
        choose_sword(&mut client, Some(19))?;
        client.wait("the market price", |app| {
            is_checked(app, "Market Average Value") && !is_checked(app, "NPC Buy Value")
        })?;
        // An own value covers the source, and an emptied field returns to it.
        client.option_type("own value", |app| named(app, OWN), "250")?;
        client.wait("the own value", |app| reads(app, RESULT) == "250")?;
        let own = named(&mut client.app, OWN).ok_or("own value")?;
        client
            .app
            .world_mut()
            .get_mut::<EditableText>(own)
            .ok_or("own value")?
            .editor_mut()
            .set_text("");
        client.wait("the market price again", |app| {
            reads(app, RESULT) == "19"
                && is_checked(app, "Market Average Value")
                && !is_checked(app, "NPC Buy Value")
        })
    })
}

/// The source that an own value covers is still the chosen one after the next login.
#[test]
fn the_price_source_under_an_own_value_outlives_the_login() -> TestResult {
    scenario(|| {
        let by_market = |app: &mut App| {
            is_checked(app, "Market Average Value") && !is_checked(app, "NPC Buy Value")
        };
        let mut client = swords(SIZES[0])?;
        choose_sword(&mut client, Some(19))?;
        client.click("Market Average Value", |app| {
            box_of(app, "Market Average Value")
        })?;
        client.wait("the market price", by_market)?;
        client.option_type("own value", |app| named(app, OWN), "250")?;
        client.wait("the own value", |app| reads(app, RESULT) == "250")?;
        let saved = client.link()?.analyser_settings().ok_or("settings")?;
        drop(client);

        let mut client = swords(SIZES[0])?;
        client.link()?.analyser_restore_settings(saved);
        choose_sword(&mut client, Some(19))?;
        client.wait("the own value again", |app| reads(app, RESULT) == "250")?;
        let own = named(&mut client.app, OWN).ok_or("own value")?;
        client
            .app
            .world_mut()
            .get_mut::<EditableText>(own)
            .ok_or("own value")?
            .editor_mut()
            .set_text("");
        client.wait("the market price again", |app| {
            reads(app, RESULT) == "19" && by_market(app)
        })
    })
}

/// Every row and the chosen item have their picture, and a valuable one has its frame.
#[test]
fn the_list_and_the_chosen_item_are_drawn_with_the_frame_of_their_value() -> TestResult {
    use crate::bevy_shell::game_ui::item_facts::pictures_in;
    scenario(|| {
        let mut client = swords(SIZES[0])?;
        let sword = Vec::from_iter(crate::play::PlayLink::definition_appearance(SWORD));
        assert_eq!(sword.len(), 1);
        let listed = row(&mut client.app, "Crystal sword").ok_or("the row")?;
        assert_eq!(pictures_in(&client.app, listed), sword);
        choose_sword(&mut client, Some(0))?;
        client.wait("the picture of the chosen item", |app| {
            let view = app.world().resource::<State>().view;
            view.is_some_and(|view| pictures_in(app, view.picture) == sword)
        })?;
        let frames = |app: &mut App| {
            let world = app.world_mut();
            world.query::<&Outline>().iter(world).count()
        };
        let before = frames(&mut client.app);
        client.option_type("own value", |app| named(app, OWN), "250")?;
        client.wait("the frames in the list and below it", |app| {
            frames(app) == before + 2
        })
    })
}

/// The server names its item types; the player reads the words of Tibia and can use the filters.
#[test]
fn a_category_of_the_server_has_the_word_of_tibia_and_its_filters() -> TestResult {
    scenario(|| {
        let mut client = game(SIZES[0])?;
        client.link()?.item_catalogue_open();
        assert_eq!(request(&mut client, "categories")?, browse(0, 0, "")?);
        let mut items = all_items();
        if let Some(first) = items.first_mut() {
            first.attributes.push((
                "Catalogue categories".into(),
                "Sword|MagicField|body".into(),
            ));
        }
        reply(&client, items)?;
        client.wait("the words of Tibia", |app| {
            ["Armors", "Magic Fields", "Swords"]
                .iter()
                .all(|name| row(app, name).is_some())
        })?;
        client.click("Swords", |app| row(app, "Swords"))?;
        assert_eq!(request(&mut client, "swords")?, browse(0, 1, "")?);
        client.wait("the filters of weapons", |app| {
            filter(app, Toggle::OneHand)
                .is_some_and(|entity| app.world().get::<InteractionDisabled>(entity).is_none())
        })
    })
}

/// `items.lua` saves the mark, so a protected item is not sold after the next login either.
#[test]
fn skip_when_quick_selling_outlives_the_login() -> TestResult {
    scenario(|| {
        const SKIP: &str = "Skip when Quick Selling";
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("client.json");
        let login = || {
            Client::new(SIZES[0], |owner, outbox| {
                let play = owner.play.take();
                *owner = HostOwner::new(Some(path.clone()))?;
                owner.enter_character(Some([7; 16]));
                owner.play = play;
                owner.phase = crate::bevy_shell::owner::Phase::Playing;
                outbox.bevy_analyser_initialize();
                outbox.bevy_market_initialize(true);
                let play = owner.play.as_ref().ok_or("play")?;
                play.link.bevy_item_details_selected(true);
                Ok(())
            })
        };
        let skipped = |client: &Client| -> TestResult<bool> {
            let shop = client.link()?.npc_shop_panel();
            Ok(shop.sale_exclusions.contains(&SWORD))
        };
        for chosen in [true, false] {
            let mut client = login()?;
            client.app.update();
            assert_eq!(skipped(&client)?, !chosen);
            show_tab(&mut client)?;
            client.click("Swords", |app| row(app, "Swords"))?;
            assert_eq!(request(&mut client, "swords")?, browse(0, 2, "")?);
            page(&client, all_items().split_off(1))?;
            client.wait("the sword", |app| row(app, "Crystal sword").is_some())?;
            choose_sword(&mut client, Some(19))?;
            client.click(SKIP, |app| box_of(app, SKIP))?;
            client.wait("the mark", |app| is_checked(app, SKIP) == chosen)?;
            drop(client);
            let mut next = login()?;
            next.app.update();
            assert_eq!(skipped(&next)?, chosen);
        }
        Ok(())
    })
}
