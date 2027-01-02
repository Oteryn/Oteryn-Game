//! The filters of the Atelier and the Workshop and the question that expires.
use super::*;

#[test]
fn atelier_filters_quality_and_locked_gems() -> TestResult {
    let mut p = model();
    let gems = &mut p.confirmed_atelier.as_mut().ok_or("atelier")?.gems;
    for (id, quality, locked) in [(1, 1, true), (2, 0, false), (3, 0, true)] {
        gems.push(atelier::GemView {
            quality,
            locked,
            ..loose_gem(id, vec![1])
        });
    }
    let (mut app, _commands, _) = fixture(p)?;
    open_tab(&mut app, GEMS);
    let shown = |app: &App| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let state = app.world().resource::<State>();
        let panel = state.seen.as_ref().ok_or("panel")?;
        Ok(super::super::atelier::shown(panel, &state.gems)
            .map(|gem| gem.id[0])
            .collect())
    };
    let world = app.world_mut();
    // The Workshop beside it has a box and a check of its own.
    let quality = world
        .query::<(Entity, &parts::Combo)>()
        .iter(world)
        .find_map(|(entity, combo)| (combo.options.first()? == "All Qualities").then_some(entity))
        .ok_or("quality box")?;
    let locked = world
        .query::<(&Text, &ChildOf)>()
        .iter(world)
        .find_map(|(text, row)| (text.0 == "Locked only").then_some(row.parent()))
        .ok_or("locked check")?;
    assert_eq!(shown(&app)?, [1, 2, 3]);
    pick(&mut app, quality, 1_usize);
    assert_eq!(shown(&app)?, [2, 3]);
    pick(&mut app, locked, true);
    assert_eq!(shown(&app)?, [3]);
    // The chosen gem is always one the player sees.
    assert_eq!(app.world().resource::<State>().gems.gem, Some([3; 16]));
    Ok(())
}

/// What the pointer over the button of this control reads.
fn hint(app: &mut App, kind: Kind) -> Result<String, Box<dyn std::error::Error>> {
    let button = control(app, kind)?;
    let hint = app.world().get::<parts::HoverText>(button).ok_or("hint")?;
    Ok(hint.0.clone())
}

#[test]
fn every_reason_against_a_reveal_or_an_upgrade_is_told() -> TestResult {
    let mut p = model();
    p.gems.selected = true;
    p.in_temple = Some(false);
    p.confirmed_resources = Some(atelier::resources::ResourceBalances {
        carried_gold: 10,
        ..default()
    });
    let atelier = p.confirmed_atelier.as_mut().ok_or("atelier")?;
    atelier.quality_quotes = vec![quote()];
    atelier.grade_quotes = vec![atelier::GradeQuote {
        kind: 0,
        grade: 1,
        gold: 2_000_000,
        fragments: 5,
    }];
    atelier.gems = (0..225).map(|id| loose_gem(id, vec![9])).collect();
    atelier.grades = vec![atelier::GradeView {
        kind: 0,
        mod_id: 9,
        grade: 0,
    }];
    let (mut app, _commands, _) = fixture(p)?;
    open_tab(&mut app, GEMS);
    let told = hint(&mut app, Kind::Reveal(0))?;
    for reason in [
        "You need at least 25,000 gold to reveal gems of this quality.",
        "You have no unrevealed gems of this quality.",
        "You can carry a maximum of 225 revealed gems. Destroy some to reveal more.",
        "You must be inside a temple to reveal gems.",
        "A lesser gem has one random basic mod.",
    ] {
        assert!(told.contains(reason), "{reason} is not in {told}");
    }
    // The only mod the server lists is chosen at once.
    open_tab(&mut app, WORKSHOP);
    assert_eq!(
        hint(&mut app, Kind::Enhance((0, 9), 1))?,
        "You need at least 2,000,000 gold to enhance mods of this quality.\n\
         You need at least 5 lesser fragments to enhance mods of this quality."
    );
    Ok(())
}

#[test]
fn wheel_opens_installed_gem_and_its_workshop_modifier() -> TestResult {
    use oteryn_client_runtime::gem_presentation as wire;
    let mut p = model();
    p.vessels[1] = Some([1; 16]);
    p.confirmed_wheel.as_mut().ok_or("wheel")?.vessels = Some(p.vessels);
    p.diagram.reply.as_mut().ok_or("diagram")?.request.vessels = p.vessels;
    p.confirmed_atelier.as_mut().ok_or("atelier")?.gems = vec![
        loose_gem(2, vec![9]),
        atelier::GemView {
            domain: 1,
            vessel: true,
            ..loose_gem(1, vec![9])
        },
    ];
    p.gems.reply = Some(wire::Reply {
        request: wire::Request {
            nonce: 4,
            revision: 3,
        },
        catalogue: "fixture".into(),
        vocation: "knight".into(),
        grades_current: true,
        qualified_gems: vec![[1; 16]],
        modifiers: vec![wire::Modifier {
            kind: 0,
            id: 9,
            name: "Fire Resistance".into(),
            effects: vec![wire::Effect {
                name: "Resistance".into(),
                target: "Fire".into(),
                unit: 0,
                values: [1000, 2000, 3000, 4000],
            }],
        }],
    });
    let mut waiting = p.clone();
    waiting.gems.pending = Some(wire::Request {
        nonce: 5,
        revision: 3,
    });
    let (waiting_app, mut commands, _) = fixture(waiting)?;
    let link = &waiting_app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    assert!(!link.wheel_lock_gem([1; 16], true));
    assert!(
        commands.try_recv().is_err(),
        "nothing changes while the gems are read"
    );
    let (mut app, _commands, _) = fixture(p)?;
    activate_kind(&mut app, Kind::Vessel(1))?;
    assert!(says(&mut app, "Lesser Guardian Gem") && says(&mut app, "Fire Resistance (I)"));
    activate_kind(&mut app, Kind::ChangeGem(1))?;
    let state = app.world().resource::<State>();
    assert_eq!((state.tab, state.gems.gem), (GEMS, Some([1; 16])));
    assert!(says(&mut app, "In vessel 2"));
    activate_kind(&mut app, Kind::Workshop((0, 9)))?;
    let state = app.world().resource::<State>();
    assert_eq!((state.tab, state.shop.modifier), (WORKSHOP, Some((0, 9))));
    assert!(says(&mut app, "+4% Resistance (Fire)"));
    let world = app.world_mut();
    let filter = world
        .query_filtered::<Entity, With<parts::Combo>>()
        .single(world)?;
    // In-Vessel Mods, then Supreme Mods and all of them again.
    let modifier = |app: &App| app.world().resource::<State>().shop.modifier;
    pick(&mut app, filter, 3_usize);
    assert_eq!(modifier(&app), Some((0, 9)));
    pick(&mut app, filter, 2_usize);
    assert_eq!(modifier(&app), None);
    assert!(!says(&mut app, "Fire Resistance"));
    pick(&mut app, filter, 0_usize);
    assert_eq!(modifier(&app), Some((0, 9)));
    let world = app.world_mut();
    world
        .query::<&mut bevy::text::EditableText>()
        .single_mut(world)?
        .editor_mut()
        .set_text("unknown modifier");
    app.update();
    app.update();
    assert_eq!(
        modifier(&app),
        None,
        "the search works while the player types"
    );
    assert!(says(&mut app, "There are no mods that match your filters."));
    Ok(())
}

#[test]
fn expired_gem_question_closes_once_without_a_quote_loop() -> TestResult {
    use oteryn_client_runtime::{
        gem_presentation as gem_wire,
        raw_feature::{CommandStatus, GatedCommandResult},
    };
    fn answer(
        app: &App,
        commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
        outbox: &Outbox,
    ) -> Result<usize, Box<dyn std::error::Error>> {
        let mut quotes = 0;
        while let Ok(command) = commands.try_recv() {
            let PlayCommand::Feature(command) = command else {
                return Err("only gem quotes are expected".into());
            };
            assert_eq!((command.capability, command.kind), (148, 6121));
            quotes += 1;
            let reply = gem_wire::Reply {
                grades_current: true,
                qualified_gems: vec![],
                request: gem_wire::Request::decode(&command.payload).ok_or("request")?,
                catalogue: "test@revision".into(),
                vocation: "knight".into(),
                modifiers: vec![gem_wire::Modifier {
                    kind: 0,
                    id: 48,
                    name: "Capacity".into(),
                    effects: vec![gem_wire::Effect {
                        name: "Capacity".into(),
                        target: String::new(),
                        unit: 1,
                        values: [500000, 550000, 600000, 750000],
                    }],
                }],
            };
            let mut state = panel(app)?;
            oteryn_client_ui::wheel_allocation::gems::apply(
                &mut state,
                &command,
                &GatedCommandResult {
                    command_id: 1,
                    server_sequence: 1,
                    status: CommandStatus::Accepted,
                    payload: reply.encode().ok_or("encode")?,
                },
            );
            outbox.bevy_wheel_state(state);
        }
        Ok(quotes)
    }
    fn captions(app: &mut App) -> Vec<(Entity, String)> {
        app.world_mut()
            .query::<(Entity, &Text)>()
            .iter(app.world())
            .map(|(entity, text)| (entity, text.0.clone()))
            .collect()
    }
    let mut p = model();
    p.gems.selected = true;
    let atelier = p.confirmed_atelier.as_mut().ok_or("atelier")?;
    atelier.quality_quotes = vec![quote()];
    atelier.gems = vec![loose_gem(1, vec![48])];
    let (mut app, mut commands, outbox) = fixture(p)?;
    open_tab(&mut app, GEMS);
    app.update();
    assert_eq!(answer(&app, &mut commands, &outbox)?, 1);
    app.update();
    activate_kind(&mut app, Kind::Destroy([1; 16]))?;
    let mut state = panel(&app)?;
    state.gems.review.as_mut().ok_or("review")?.expires = std::time::Instant::now();
    outbox.bevy_wheel_state(state);

    let mut quotes = 0;
    for _ in 0..3 {
        app.update();
        quotes += answer(&app, &mut commands, &outbox)?;
    }
    let settled = captions(&mut app);
    for _ in 0..5 {
        app.update();
        quotes += answer(&app, &mut commands, &outbox)?;
    }
    assert!(quotes <= 1, "one expiry asked for {quotes} quotes");
    assert_eq!(
        captions(&mut app),
        settled,
        "an unchanged Atelier keeps its window"
    );
    assert!(panel(&app)?.gems.review.is_none());
    assert!(
        settled
            .iter()
            .any(|(_, text)| text.contains("The review expired"))
    );

    activate_kind(&mut app, Kind::Destroy([1; 16]))?;
    assert!(panel(&app)?.gems.review.is_some());
    activate_caption(&mut app, "No")?;
    app.update();
    assert!(
        !captions(&mut app)
            .iter()
            .any(|(_, text)| text.contains("The review expired")),
        "a new review replaces the expiry notice"
    );
    activate_kind(&mut app, Kind::Destroy([1; 16]))?;
    activate_caption(&mut app, "Yes")?;
    app.update();
    assert_eq!(
        mutation(&mut commands)?,
        atelier::Mutation::Dismantle { gem: [1; 16] }
    );
    Ok(())
}
