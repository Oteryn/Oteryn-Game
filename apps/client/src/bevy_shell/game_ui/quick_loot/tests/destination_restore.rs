use super::*;

#[test]
fn gold_pouch_button_selects_the_owned_pouch_without_an_item_handle() -> TestResult {
    for category in [None, Some(Category::Gold)] {
        use oteryn_session::quick_loot::{
            CAPABILITY_QUICK_LOOT_TARGET_HANDLES, COMMAND_TYPE_QUICK_LOOT_V2,
            QuickLootTargetVersion, decode_quick_loot_target_request,
        };

        let (mut app, mut commands, outbox) = fixture(true)?;
        outbox.bevy_quick_loot_v2_selected();
        open(&mut app)?;
        let gold_pouch = control(
            &mut app,
            Kind::Request(Action::Destination {
                category,
                recipient: Recipient::GoldPouch,
                id: None,
                fallback: true,
            }),
        )?;
        app.world_mut().trigger(Activate { entity: gold_pouch });
        let PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
            return Err("wrong command".into());
        };
        assert_eq!(
            (command.capability, command.command_type),
            (
                CAPABILITY_QUICK_LOOT_TARGET_HANDLES,
                COMMAND_TYPE_QUICK_LOOT_V2
            ),
        );
        let (version, wire) = decode_quick_loot_target_request(&command.payload)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(version, QuickLootTargetVersion::V2);
        assert_eq!(wire.action, QuickLootAction::Assign);
        assert_eq!(wire.category, category);
        assert_eq!(wire.recipient, Some(Recipient::GoldPouch));
        assert_eq!(wire.recipient_id, None);
        assert!(wire.fallback_to_main);
        outbox.bevy_quick_loot_response(&ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: Vec::new(),
        });
        app.update();
        let loot = panel(&app)?;
        assert!(loot.pending.is_none());
        assert!(loot.destinations.contains(&Action::Destination {
            category,
            recipient: Recipient::GoldPouch,
            id: None,
            fallback: true,
        }));
    }
    Ok(())
}

#[test]
fn restored_filter_mode_is_visible_before_the_first_edit() -> TestResult {
    use oteryn_session::quick_loot::{QuickLootFilterSnapshot, encode_quick_loot_filter_snapshot};

    let (mut app, mut commands, outbox) = fixture(true)?;
    let snapshot = encode_quick_loot_filter_snapshot(&QuickLootFilterSnapshot {
        active_mode: Mode::Accept,
        skipped_definition_refs: Default::default(),
        accepted_definition_refs: Default::default(),
    })
    .map_err(|error| format!("{error:?}"))?;
    outbox.bevy_quick_loot_filter_snapshot(&snapshot)?;
    open(&mut app)?;
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Confirmed: only listed items")
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}
