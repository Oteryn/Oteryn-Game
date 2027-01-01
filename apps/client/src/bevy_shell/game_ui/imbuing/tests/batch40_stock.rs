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
