use super::*;
use crate::bevy_shell::{game_ui::coin_market, owner::Phase};
use oteryn_client_runtime::{coin_market as coin_wire, server_mechanic::ServerMechanicCommand};

fn named(app: &mut App, name: &str) -> Result<Entity, Box<dyn std::error::Error>> {
    app.world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, candidate)| (candidate.as_str() == name).then_some(entity))
        .ok_or_else(|| format!("missing {name}").into())
}

fn request(
    commands: &mut CommandsReceiver,
) -> Result<ServerMechanicCommand, Box<dyn std::error::Error>> {
    match commands.try_recv()? {
        PlayCommand::ServerMechanic(command) => {
            assert_eq!(
                (command.capability, command.command_type),
                (coin_wire::CAPABILITY, coin_wire::COMMAND)
            );
            Ok(command)
        }
        _ => Err("expected a coin market request".into()),
    }
}

fn notice(app: &mut App) -> Result<String, Box<dyn std::error::Error>> {
    let notice = named(app, "coin_market.notice")?;
    Ok((app.world().get::<Text>(notice).ok_or("the notice")?.0).clone())
}
fn stopped(app: &mut App, name: &str) -> Result<bool, Box<dyn std::error::Error>> {
    let button = named(app, name)?;
    let entity = app.world().entity(button);
    Ok(entity.contains::<bevy::ui::InteractionDisabled>())
}
fn press(app: &mut App, name: &str) -> TestResult {
    let button = named(app, name)?;
    app.world_mut().trigger(Activate { entity: button });
    Ok(())
}
/// The server's answer to the last request.
fn answer(outbox: &Outbox, id: u64, reply: &serde_json::Value) -> TestResult {
    outbox.bevy_coin_market_response(&GatedCommandResult {
        command_id: id,
        server_sequence: id,
        status: CommandStatus::Accepted,
        payload: coin_wire::encode_reply(&reply.to_string())
            .map_err(|error| format!("{error:?}"))?,
    });
    Ok(())
}
/// A book with the last five coins of one sell offer.
fn five_coins(price: u64) -> serde_json::Value {
    serde_json::json!({"result": "ok", "offers": [{
        "offer": "07070707-0707-7007-8007-070707070707",
        "remaining": 5, "price": price, "side": "sell", "state": 1,
    }]})
}
fn coins(app: &App) -> Result<oteryn_client_ui::market::CoinPanel, &'static str> {
    let play = app.world().non_send::<HostOwner>().play.as_ref();
    Ok(play.ok_or("play")?.link.market_panel().coins)
}

/// The market and the coin market as the client shows them.
fn dress(app: &mut App) {
    app.world_mut().non_send_mut::<HostOwner>().phase = Phase::Playing;
    app.init_resource::<InputFocus>()
        .insert_resource(Skins {
            buttons: source::ButtonImages {
                up: Handle::default(),
                down: Handle::default(),
            },
            checked: Handle::default(),
            unchecked: Handle::default(),
            frame: Handle::default(),
            inset: Handle::default(),
            font: Handle::default(),
        })
        .add_systems(Update, project);
    coin_market::install(app);
    app.world_mut().resource_mut::<State>().seen = None;
}

#[test]
fn coin_market_accept_sends_the_shown_terms_once_and_only_from_its_session() -> TestResult {
    let (mut app, mut commands, outbox, _) = app()?;
    dress(&mut app);
    app.update();
    press(&mut app, "market.operations.coins")?;
    let book = request(&mut commands)?;
    assert_eq!(
        coin_wire::decode(&book.payload)
            .map_err(|error| format!("{error:?}"))?
            .action,
        1
    );
    app.update();
    // The lists are drawn again with every answer and keep their scroll position.
    let world = app.world_mut();
    let kept = world
        .query::<&crate::bevy_shell::game_ui::dialog::RememberScroll>()
        .iter(world)
        .filter(|kept| kept.0 == "coin_market")
        .count();
    assert_eq!(kept, 2);
    assert!(stopped(&mut app, "coin_market.accept.sell")?);
    answer(&outbox, 1, &serde_json::json!({"result": "depot_required"}))?;
    app.update();
    assert_eq!(
        notice(&mut app)?,
        "Open the Coin Market while standing at a depot."
    );

    // A sum beyond every number is no offer: nothing is sent.
    press(&mut app, "coin_market.tab.market")?;
    assert_eq!(request(&mut commands)?, book);
    answer(&outbox, 1, &five_coins(u64::MAX))?;
    app.update();
    press(&mut app, "coin_market.accept.sell")?;
    assert!(commands.try_recv().is_err());
    app.update();
    assert_eq!(notice(&mut app)?, "Invalid amount or price.");

    press(&mut app, "coin_market.tab.market")?;
    assert_eq!(request(&mut commands)?, book);
    answer(&outbox, 2, &five_coins(100))?;
    app.update();
    assert_eq!(notice(&mut app)?, "");
    assert!(!stopped(&mut app, "coin_market.accept.sell")?);
    // A window on top keeps the press from the trade.
    let modal = app
        .world_mut()
        .spawn((GameModal, GlobalZIndex(999), Node::default()))
        .id();
    press(&mut app, "coin_market.accept.sell")?;
    assert!(commands.try_recv().is_err());
    app.world_mut().despawn(modal);
    app.update();
    press(&mut app, "coin_market.accept.sell")?;
    let accepted = request(&mut commands)?;
    let decoded = coin_wire::decode(&accepted.payload).map_err(|error| format!("{error:?}"))?;
    assert_eq!((decoded.action, decoded.amount), (5, 5));
    assert_eq!(
        decoded.offer,
        [7, 7, 7, 7, 7, 7, 0x70, 7, 0x80, 7, 7, 7, 7, 7, 7, 7]
    );
    press(&mut app, "coin_market.accept.sell")?;
    assert!(commands.try_recv().is_err());

    // The recorded trade still waits for the Platform, so its confirmation is retained while the
    // book is read again.
    let operation = coins(&app)?.last_operation;
    let recorded = serde_json::json!({
        "result": "ok", "operation": operation, "kind": "settle", "amount": 5, "price": 100,
        "pending": true, "error": "", "receipt": null,
    });
    answer(&outbox, 3, &recorded)?;
    app.update();
    assert_eq!(request(&mut commands)?, book);
    answer(&outbox, 4, &five_coins(100))?;
    app.update();
    assert_eq!(notice(&mut app)?, "This trade is still being settled.");
    assert!(stopped(&mut app, "coin_market.accept.sell")?);
    // Asking what became of the trade sends its number and never the trade again.
    press(&mut app, "coin_market.check")?;
    let asked = request(&mut commands)?;
    let asked = coin_wire::decode(&asked.payload).map_err(|error| format!("{error:?}"))?;
    let number: String = (asked.offer.iter())
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!((asked.action, number), (8, operation.replace('-', "")));
    answer(&outbox, 5, &recorded)?;
    app.update();
    assert_eq!(request(&mut commands)?, book);
    answer(&outbox, 6, &five_coins(100))?;
    app.update();
    let retained = coins(&app)?;
    press(&mut app, "coin_market.retry")?;
    assert_eq!(request(&mut commands)?, accepted);
    press(&mut app, "coin_market.retry")?;
    assert!(commands.try_recv().is_err());
    app.update();
    press(&mut app, "coin_market.close")?;
    assert!(commands.try_recv().is_err());
    assert!(!coins(&app)?.open);
    app.update();
    assert!(named(&mut app, "coin_market.overlay").is_err());

    // A press for one session never reaches the next one.
    outbox.bevy_coin_market_panel(retained.clone());
    app.update();
    let (replacement, mut replacement_commands, replacement_outbox) = play_channel();
    replacement_outbox.bevy_market_initialize(true);
    replacement_outbox.bevy_coin_market_panel(retained);
    let active = &mut app.world_mut().non_send_mut::<HostOwner>().play;
    let original = std::mem::replace(&mut active.as_mut().ok_or("play")?.link, replacement);
    press(&mut app, "coin_market.retry")?;
    assert!(replacement_commands.try_recv().is_err());
    assert!(commands.try_recv().is_err());
    drop(original);

    app.update();
    press(&mut app, "coin_market.retry")?;
    assert_eq!(request(&mut replacement_commands)?, accepted);
    answer(
        &replacement_outbox,
        1,
        &serde_json::json!({"result": "junior"}),
    )?;
    app.update();
    assert_eq!(
        notice(&mut app)?,
        "Junior characters cannot trade coins. Use a character that has graduated."
    );
    Ok(())
}

#[test]
fn an_answer_keeps_the_coin_market_and_an_equal_one_its_buttons() -> TestResult {
    const NAMES: [&str; 3] = [
        "coin_market.overlay",
        "coin_market.panel",
        "coin_market.close",
    ];
    const BOOK: &str = "coin_market.tab.market";
    fn entities(app: &mut App) -> Result<Vec<Entity>, Box<dyn std::error::Error>> {
        NAMES.iter().map(|name| named(app, name)).collect()
    }
    fn reads(app: &mut App, total: &str) -> bool {
        let world = app.world_mut();
        world
            .query::<&Text>()
            .iter(world)
            .any(|text| text.0 == total)
    }
    let (mut app, mut commands, outbox, _) = app()?;
    dress(&mut app);
    // The amount writes the price of the chosen offer beside its slider.
    app.add_systems(Last, crate::bevy_shell::game_ui::parts::amount::project);
    app.update();
    press(&mut app, "market.operations.coins")?;
    request(&mut commands)?;
    answer(&outbox, 1, &five_coins(100))?;
    app.update();
    let shown = entities(&mut app)?;
    assert!(!stopped(&mut app, BOOK)?);
    assert!(reads(&mut app, "Total: 500"));

    // The question stops the buttons where they are, and the same book frees them.
    press(&mut app, BOOK)?;
    request(&mut commands)?;
    app.update();
    assert_eq!(entities(&mut app)?, shown);
    assert!(stopped(&mut app, BOOK)?);
    answer(&outbox, 2, &five_coins(100))?;
    app.update();
    assert_eq!(entities(&mut app)?, shown);
    assert!(!stopped(&mut app, BOOK)?);

    press(&mut app, BOOK)?;
    request(&mut commands)?;
    answer(&outbox, 3, &five_coins(777))?;
    app.update();
    assert!(reads(&mut app, "Total: 3,885"));
    let changed = entities(&mut app)?;
    assert_eq!(changed[..2], shown[..2]);
    assert_ne!(changed[2], shown[2]);
    Ok(())
}
