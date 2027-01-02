//! The account, the badges and the prey of the own character on its pages.
use super::*;
use oteryn_client_runtime::{
    cyclopedia_character::{Badge, badge_visibility::Reply, profile::Profile},
    premium_overview::{Overview, State as PremiumState},
    prey::PreyResponse,
};
use oteryn_session::prey;

fn link(app: &App) -> Result<&crate::play::PlayLink, Box<dyn std::error::Error>> {
    let owner = app.world().non_send::<HostOwner>();
    Ok(&owner.play.as_ref().ok_or("playing")?.link)
}

#[test]
fn the_statistics_name_the_account_and_the_earned_badges() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    general_response(&outbox)?;
    app.update();
    let page = texts(&mut app).join("\n");
    assert!(page.contains("Online: Yes"), "{page}");
    assert!(!page.contains("Account Status"), "{page}");

    outbox.premium_game_initialize(true);
    link(&app)?.premium_overview_refresh();
    let PlayCommand::Feature(asked) = commands.try_recv()? else {
        return Err("the question for the premium state".into());
    };
    let free = Overview {
        state: PremiumState::None,
        authority_revision: 1,
        observed_at_us: 0,
        expires_at_us: None,
        valid_for_us: 0,
        features: vec![],
    };
    outbox.premium_game_result(
        &asked,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: free.encode().ok_or("premium state")?,
        },
    );
    app.update();
    let page = texts(&mut app).join("\n");
    assert!(page.contains("Account Status: Free"), "{page}");

    click(&mut app, Kind::Tab(Tab::Badges))?;
    command(&outbox, &mut commands)?;
    let badges = Reply {
        earned: vec![Badge::VeteranHero],
        hidden: Vec::new(),
    };
    response(&outbox, badges.encode().map_err(|_| "badges")?);
    app.update();
    click(&mut app, Kind::Tab(Tab::General))?;
    command(&outbox, &mut commands)?;
    general_response(&outbox)?;
    app.update();
    let shown = texts(&mut app);
    assert!(shown.iter().any(|text| text == "Veteran Hero"), "{shown:?}");
    assert!(!shown.iter().any(|text| text.contains("Senior Hero")));
    Ok(())
}

#[test]
fn the_profile_names_the_hunted_prey() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    click(
        &mut app,
        Kind::Tab(Tab::Character(CharacterTab::Inspection)),
    )?;
    command(&outbox, &mut commands)?;
    let profile = Profile {
        character: [7; 16],
        name: "Explorer".into(),
        badges: Vec::new(),
        equipment: Vec::new(),
    };
    response(&outbox, profile.encode().map_err(|_| "profile")?);
    app.update();
    assert!(!texts(&mut app).iter().any(|text| text == "Dragon"));

    outbox.bevy_prey_initialize(true);
    link(&app)?.prey_set_open(true);
    link(&app)?.prey_request(oteryn_client_ui::prey::Intent::Refresh);
    let slots = (1..=3)
        .map(|slot| prey::Slot {
            slot,
            state: if slot == 1 { 2 } else { 0 },
            creatures: Vec::new(),
            selected: if slot == 1 {
                "oteryn:creature.dragon".into()
            } else {
                String::new()
            },
            bonus: 1,
            grade: 7,
            percent: 19,
            hunting_seconds: 3660,
            option: 0,
            free_reroll_at: 0,
            chosen_tier: 1,
            allowed_tier: 1,
            selection_epoch: 1,
        })
        .collect();
    let reply = prey::Reply {
        status: 0,
        wildcard_balance: 5,
        list_size: 9,
        expansion_owned: false,
        offered_today: vec![],
        offered_next: String::new(),
        slots,
    };
    outbox.bevy_prey_result(&PreyResponse {
        request: prey::Request::Query,
        status: CommandStatus::Accepted,
        payload: prey::encode_reply(&reply).map_err(|error| format!("{error:?}"))?,
        current: None,
    });
    // The open page follows the other window.
    app.update();
    let shown = texts(&mut app);
    assert!(shown.iter().any(|text| text == "Dragon"), "{shown:?}");
    Ok(())
}
