use super::*;
use bevy::picking::{
    events::{Pointer, PointerClick},
    pointer::{Location, PointerButton, PointerId},
};

#[test]
fn managed_category_picker_blocks_submission_after_premium_expires() -> TestResult {
    use oteryn_client_runtime::premium_overview::{Overview, State as PremiumState};
    use oteryn_client_ui::quick_loot::{DestinationEdit, DestinationKind};
    use oteryn_session::{
        CharacterInventory, GatedCommandResult, ItemEntry,
        quick_loot::{QuickLootDestinations, encode_quick_loot_destinations},
    };

    let (mut app, mut commands, outbox) = fixture(true)?;
    outbox.bevy_quick_loot_destinations_selected();
    outbox.premium_game_initialize(true);
    let backpack = ItemEntry {
        handle: 10.try_into()?,
        item_definition_ref: 42.try_into()?,
        appearance_id: 0,
        count: 1.try_into()?,
        sub_type: 0,
    };
    crate::play::PlayLink::bevy_items_fixture(
        &outbox,
        Some(CharacterInventory {
            main_backpack: Some(backpack),
            ..default()
        }),
        None,
        true,
        true,
    );
    let observe_premium = |app: &App,
                           commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
                           active: bool|
     -> TestResult {
        let owner = app.world().non_send::<HostOwner>();
        let link = &owner.play.as_ref().ok_or("play")?.link;
        link.premium_overview_refresh();
        let PlayCommand::Feature(query) = commands.try_recv()? else {
            return Err("premium query missing".into());
        };
        let revision = if active { 1 } else { 2 };
        outbox.premium_game_result(
            &query,
            &GatedCommandResult {
                command_id: revision,
                server_sequence: revision,
                status: CommandStatus::Accepted,
                payload: Overview {
                    state: if active {
                        PremiumState::Active
                    } else {
                        PremiumState::Expired
                    },
                    authority_revision: revision,
                    observed_at_us: if active { 0 } else { 60_000_000 },
                    expires_at_us: Some(60_000_000),
                    valid_for_us: if active { 60_000_000 } else { 0 },
                    features: vec![],
                }
                .encode()
                .ok_or("premium observation")?,
            },
        );
        assert_eq!(link.quick_loot_premium().1 == Some(true), active);
        Ok(())
    };
    observe_premium(&app, &mut commands, true)?;
    open(&mut app)?;
    assert_eq!(
        managed_request(&mut commands)?.action,
        QuickLootAction::ReviewDestinations
    );
    let saved = QuickLootDestinations {
        loot: vec![],
        obtain: vec![],
        fallback_to_main: false,
    };
    outbox.bevy_quick_loot_destinations_response(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: encode_quick_loot_destinations(&saved).map_err(|error| format!("{error:?}"))?,
    });
    app.update();

    let clear = control(
        &mut app,
        Kind::Request(Action::Managed(DestinationEdit::Clear(
            DestinationKind::Loot,
            Some(Category::Gold),
        ))),
    )?;
    let row = app
        .world()
        .get::<ChildOf>(clear)
        .ok_or("category row")?
        .parent();
    let picker = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| {
            let button = parent.parent();
            (text.0 == "Set"
                && app
                    .world()
                    .get::<ChildOf>(button)
                    .is_some_and(|parent| parent.parent() == row))
            .then_some(button)
        })
        .ok_or("category picker")?;
    app.world_mut().trigger(Activate { entity: picker });
    app.update();
    assert!(app.world().resource::<LootPick>().active());
    let crosshair = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, name)| (name.as_str() == "quick_loot.crosshair").then_some(entity))
        .ok_or("crosshair")?;
    observe_premium(&app, &mut commands, false)?;
    app.world_mut().trigger(PointerClick {
        entity: crosshair,
        pointer: Pointer::new(
            PointerId::Mouse,
            Location {
                target: bevy::camera::NormalizedRenderTarget::None {
                    width: 620,
                    height: 400,
                },
                position: Vec2::ZERO,
            },
        ),
        button: PointerButton::Primary,
        hit: bevy::picking::backend::HitData::new(Entity::PLACEHOLDER, 0., None, None),
        duration: std::time::Duration::ZERO,
        count: 1,
    });
    assert!(
        commands.try_recv().is_err(),
        "expired Premium must block the assignment"
    );
    app.world_mut().flush();
    assert!(!app.world().resource::<LootPick>().active());
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Premium access has expired or could not be confirmed.")
    );
    // Distributing the items of a bag is a premium order too.
    let distribute = button_with_caption(&mut app, "Distribute items")?;
    app.world_mut().trigger(Activate { entity: distribute });
    app.update();
    assert!(button_with_caption(&mut app, "Container #42 (10)").is_err());
    assert!(commands.try_recv().is_err());
    Ok(())
}
