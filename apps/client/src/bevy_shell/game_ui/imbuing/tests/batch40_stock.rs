//! What the player sees of the own materials and gold, of the effect and of the premium crown.
use super::*;
use carried::Carried;
use oteryn_client_runtime::imbuement_details::{Material, Quote, Reply};

const FLUID: &str = "oteryn:item.tibia.i11466";

fn stack(key: &str, handle: u64, count: u32) -> Result<ItemEntry, Box<dyn std::error::Error>> {
    Ok(ItemEntry {
        appearance_id: 0,
        handle: handle.try_into()?,
        item_definition_ref: crate::play::PlayLink::key_definition(key)
            .ok_or("the item")?
            .try_into()?,
        count: count.try_into()?,
        sub_type: 0,
    })
}
/// A Strike for 4 fluids and 500 gold; the player has 3 fluids and 1,234 gold.
fn fixture() -> Result<ShrineWidgetFixture, Box<dyn std::error::Error>> {
    let mut panel = panel();
    panel.slot = 1;
    if let Some(window) = &mut panel.window {
        window.offers[0].requires_premium = true;
    }
    panel.details = Some(Reply {
        item: ItemHandle::MIN,
        quotes: vec![Quote {
            family: 1,
            tier: 2,
            gold: 500,
            requires_premium: true,
            recipe_available: true,
            success_percent: 75,
            materials: vec![Material {
                definition_key: FLUID.into(),
                quantity: 4,
            }],
        }],
    });
    Ok(ShrineWidgetFixture {
        panel,
        items: vec![],
        selection: Selection {
            slot: Some(1),
            offer: Some(0),
            carried: Some(Carried(vec![
                stack(FLUID, 1, 1)?,
                stack(FLUID, 2, 2)?,
                stack("oteryn:item.tibia.i3031", 3, 34)?,
                stack("oteryn:item.tibia.i3035", 4, 12)?,
            ])),
            ..Default::default()
        },
    })
}

#[test]
fn the_shrine_counts_the_players_materials_and_gold() -> TestResult {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .insert_resource(fixture()?)
        .add_systems(
            Startup,
            (crate::bevy_shell::ui::setup, render_shrine_widget).chain(),
        );
    app.update();
    let world = app.world_mut();
    let shown: Vec<(String, Color)> = world
        .query::<(&Text, &TextColor)>()
        .iter(world)
        .map(|(text, color)| (text.0.clone(), color.0))
        .collect();
    let (_, missing) = shown
        .iter()
        .find(|(text, _)| text == "3/4")
        .ok_or("the count of the material")?;
    assert_eq!(*missing, Color::srgb_u8(0xc0, 0x40, 0x40));
    assert!(shown.iter().any(|(text, _)| text == "1,234"), "the gold");
    assert!(
        shown.iter().any(
            |(text, _)| text.starts_with("+15% critical extra damage, +5% critical hit chance")
        ),
        "the effect"
    );
    let crowns = world
        .query::<&Name>()
        .iter(world)
        .filter(|name| name.as_str() == "imbuing.premium")
        .count();
    assert_eq!(crowns, 1);
    Ok(())
}

#[test]
fn the_effect_speaks_polish() -> TestResult {
    use oteryn_client_ui::localization::{Language, with_language};
    let fixture = fixture()?;
    let texts = with_language(Language::Pl, || shrine_widget_text(fixture));
    assert!(texts.iter().any(|text| {
        text.contains("+15% dodatkowych obrażeń krytycznych, +5% szansy na trafienie krytyczne")
    }));
    assert!(
        texts
            .iter()
            .any(|text| text.contains("Policzono w głównym plecaku"))
    );
    Ok(())
}

/// The button that clears the slot, and whether it is usable.
fn clear_button(app: &mut App) -> Option<(Entity, bool)> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Control, Has<bevy::ui::InteractionDisabled>)>()
        .iter(world)
        .find_map(|(entity, control, stopped)| {
            matches!(control.kind, Kind::Clear).then_some((entity, !stopped))
        })
}

fn shown(app: &mut App, wanted: &str) -> Option<Color> {
    let world = app.world_mut();
    world
        .query::<(&Text, &TextColor)>()
        .iter(world)
        .find_map(|(text, color)| (text.0 == wanted).then_some(color.0))
}

#[test]
fn the_shrine_counts_the_bank_and_clears_only_what_the_player_can_pay() -> TestResult {
    use oteryn_client_runtime::npc_shop::resources;
    let (owner, mut commands, outbox) = host()?;
    outbox.bevy_market_resources_selected();
    let link = &owner.play.as_ref().ok_or("play")?.link;
    link.imbue_item(NonZeroU64::MIN);
    link.open_imbue();
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    for (bank, usable) in [(20, false), (1_200, true)] {
        publish(&outbox, &panel());
        app.update();
        let mut asked = false;
        while let Ok(command) = commands.try_recv() {
            asked |= matches!(
                command,
                crate::combat_input::PlayCommand::Feature(command)
                    if command.kind == resources::COMMAND_TYPE_ATELIER_RESOURCES_QUERY
            );
        }
        assert!(asked, "the gold is counted");
        outbox.market_funds_result(&oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Accepted,
            payload: resources::encode_reply(&resources::ResourceBalances {
                carried_gold: 34,
                bank_gold: bank,
                ..default()
            }),
        });
        app.update();
        let total = crate::bevy_shell::game_ui::shared::thousands(34 + bank);
        assert!(shown(&mut app, &total).is_some(), "{total}");
        let (button, active) = clear_button(&mut app).ok_or("the clear button")?;
        assert_eq!(active, usable);
        let price = shown(&mut app, "100").ok_or("the price")?;
        assert_eq!(price != Color::srgb_u8(0xc0, 0x40, 0x40), usable);
        let hint = app
            .world()
            .get::<crate::bevy_shell::game_ui::parts::HoverText>(button)
            .ok_or("the hint")?;
        assert!(hint.0.starts_with("Your needs have changed?"), "{}", hint.0);
        // The window opens again after the player went to the bank.
        let play = app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?;
        let panel = play.link.imbue_panel();
        play.link
            .imbue_dispatch_bound(&panel, ImbueViewAction::Close);
        app.update();
        let play = app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?;
        play.link.imbue_item(NonZeroU64::MIN);
        play.link.open_imbue();
    }
    Ok(())
}
