use super::*;

#[test]
fn prey_reroll_projects_each_available_refusal_receipt() -> TestResult {
    use crate::combat_input::PlayCommand;
    use oteryn_client_ui::prey::{CommandStatus, PreyResponse, prey};

    for (status, receipt, expected) in [
        (
            CommandStatus::Accepted,
            Some(prey::STATUS_NO_CANDIDATES),
            "No complete list of unoffered creatures is available today. No gold was charged.",
        ),
        (
            CommandStatus::DuplicateReplay,
            Some(prey::STATUS_NO_CANDIDATES),
            "No complete list of unoffered creatures is available today. No gold was charged.",
        ),
        (
            CommandStatus::Rejected,
            None,
            "The server refused this action; refresh the list before trying again.",
        ),
        (
            CommandStatus::DuplicateOutcomeExpired,
            None,
            "The server no longer has the result of this Prey action. Refresh to check its outcome.",
        ),
    ] {
        let (mut app, mut commands) = fixture()?;
        click(&mut app, Kind::Reroll(2))?;
        app.update();
        click(&mut app, Kind::Confirm)?;
        let PlayCommand::Prey(request) = commands.try_recv()? else {
            return Err("expected a Prey command".into());
        };
        assert_eq!(request, prey::Request::ListReroll { slot: 2 });
        let payload = if let Some(status) = receipt {
            let mut reply = prey_reply(5, 0);
            reply.status = status;
            prey::encode_reply(&reply).map_err(|error| format!("{error:?}"))?
        } else {
            Vec::new()
        };
        app.world()
            .non_send::<crate::play::Outbox>()
            .bevy_prey_result(&PreyResponse {
                request,
                status,
                payload,
                current: None,
            });
        app.update();
        assert!(
            app.world_mut()
                .query::<&Text>()
                .iter(app.world())
                .any(|text| text.0 == expected),
            "missing Prey feedback: {expected}"
        );
    }
    Ok(())
}

#[test]
fn prey_native_actions_show_typed_selection_and_difficulty_refusals() -> TestResult {
    use crate::combat_input::PlayCommand;
    use oteryn_client_ui::prey::{CommandStatus, PreyResponse, prey};

    for (status, expected) in [
        (
            prey::STATUS_CONTENT_UNAVAILABLE,
            "This creature’s loot is unavailable for Prey.",
        ),
        (
            prey::STATUS_INVALID_TIER,
            "This difficulty is unavailable at your current level.",
        ),
        (
            prey::STATUS_NOT_OFFERED,
            "This creature has not been offered to you today.",
        ),
        (
            prey::STATUS_OCCUPIED,
            "This creature is already in another Prey slot.",
        ),
    ] {
        let (mut app, mut commands) = fixture()?;
        let mut current = prey_reply(5, 0);
        current.slots[1].allowed_tier = 2;
        let respond = |app: &mut App, request, reply| -> TestResult {
            let payload = prey::encode_reply(&reply).map_err(|error| format!("{error:?}"))?;
            app.world()
                .non_send::<crate::play::Outbox>()
                .bevy_prey_result(&PreyResponse {
                    request,
                    status: CommandStatus::Accepted,
                    payload,
                    current: None,
                });
            app.update();
            Ok(())
        };
        click(&mut app, Kind::Refresh)?;
        assert!(matches!(
            commands.try_recv()?,
            PlayCommand::Prey(prey::Request::Query)
        ));
        respond(&mut app, prey::Request::Query, current.clone())?;

        let request = match status {
            prey::STATUS_CONTENT_UNAVAILABLE => {
                click(&mut app, Kind::Select(2, 1))?;
                app.update();
                click(&mut app, Kind::Choose(2, 1))?;
                prey::Request::Select { slot: 2, index: 1 }
            }
            prey::STATUS_INVALID_TIER => {
                click_caption(&mut app, "Difficulty 2")?;
                prey::Request::SetTier { slot: 2, tier: 2 }
            }
            _ => {
                let creature = "oteryn:creature.rat".to_owned();
                click_caption(&mut app, "Offered today · Slot 2")?;
                let query = prey::Request::OfferedToday {
                    slot: 2,
                    after: String::new(),
                };
                assert!(matches!(commands.try_recv()?, PlayCommand::Prey(sent) if sent == query));
                let mut offers = current.clone();
                offers.offered_today.push(prey::OfferedCreature {
                    creature: creature.clone(),
                    price_gold: 45000,
                    occupied_slot: 0,
                });
                respond(&mut app, query, offers)?;
                click_caption(&mut app, "Pick rat again · 45000 gold")?;
                assert!(commands.try_recv().is_err());
                app.update();
                click_caption(&mut app, "Confirm pick again")?;
                prey::Request::PickAgain {
                    slot: 2,
                    creature,
                    expected_price_gold: 45000,
                }
            }
        };
        assert!(matches!(commands.try_recv()?, PlayCommand::Prey(sent) if sent == request));
        current.status = status;
        respond(&mut app, request, current)?;
        assert!(
            app.world_mut()
                .query::<&Text>()
                .iter(app.world())
                .any(|text| text.0 == expected),
            "missing Prey feedback: {expected}"
        );
    }
    Ok(())
}

#[test]
fn prey_refresh_discards_previous_reset_offers_and_cursor() -> TestResult {
    use crate::combat_input::PlayCommand;
    use oteryn_client_ui::prey::{CommandStatus, PreyResponse, prey};

    let (mut app, mut commands) = fixture()?;
    let respond = |app: &mut App, request, reply| -> TestResult {
        app.world()
            .non_send::<crate::play::Outbox>()
            .bevy_prey_result(&PreyResponse {
                request,
                status: CommandStatus::Accepted,
                payload: prey::encode_reply(&reply).map_err(|error| format!("{error:?}"))?,
                current: None,
            });
        app.update();
        Ok(())
    };
    let request_offers = prey::Request::OfferedToday {
        slot: 2,
        after: String::new(),
    };
    let creature = "oteryn:creature.rat".to_owned();
    let current = prey_reply(5, 0);
    let mut yesterday = current.clone();
    yesterday.offered_today.push(prey::OfferedCreature {
        creature: creature.clone(),
        price_gold: 45000,
        occupied_slot: 0,
    });
    yesterday.offered_next = creature.clone();

    observe_server_time(&app, 86_399)?;
    click_caption(&mut app, "Offered today · Slot 2")?;
    assert!(matches!(commands.try_recv()?, PlayCommand::Prey(sent) if sent == request_offers));
    respond(&mut app, request_offers.clone(), yesterday)?;
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "More offered creatures")
    );
    click_caption(&mut app, "Pick rat again · 45000 gold")?;
    app.update();
    click(&mut app, Kind::Cancel)?;
    app.update();

    observe_server_time(&app, 86_400)?;
    click(&mut app, Kind::Refresh)?;
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::Prey(prey::Request::Query)
    ));
    respond(&mut app, prey::Request::Query, current.clone())?;
    assert!(click_caption(&mut app, "Pick rat again · 45000 gold").is_err());
    assert!(click_caption(&mut app, "More offered creatures").is_err());
    assert!(commands.try_recv().is_err());

    click_caption(&mut app, "Offered today · Slot 2")?;
    assert!(matches!(commands.try_recv()?, PlayCommand::Prey(sent) if sent == request_offers));
    let mut today = current;
    today.offered_today.push(prey::OfferedCreature {
        creature: creature.clone(),
        price_gold: 46000,
        occupied_slot: 0,
    });
    respond(&mut app, request_offers, today)?;
    click_caption(&mut app, "Pick rat again · 46000 gold")?;
    app.update();
    click_caption(&mut app, "Confirm pick again")?;
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::Prey(prey::Request::PickAgain { slot: 2, creature: key, expected_price_gold: 46000 })
        if key == creature
    ));
    Ok(())
}
