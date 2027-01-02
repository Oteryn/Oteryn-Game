//! The player uses every button of the character list that leaves it: the page for a new
//! character, the reload, and the account window with Premium, the coins and the bazaar. The
//! list comes back each time, and the game login has its own sign-in.
use super::*;
use crate::account_services::test_server::MockPlatform;

const ARI: &str = "01890a5d-ac96-774b-bcce-b302099a8058";
const AUCTIONS: &str = "GET /api/v1/native-account/bazaar/auctions?";
const GAME_SCOPE: &str = "scope=game%3Aticket";
const SERVICES_SCOPE: &str = "scope=game%3Aaccount-services";

/// The button of the list the player sees now; a closing list keeps its buttons for a frame.
fn picker(app: &mut App, id: &str) -> Option<Entity> {
    let request = app.world().non_send::<HostOwner>().selection.pending()?.id;
    let world = app.world_mut();
    world
        .query::<(Entity, &PickerControl)>()
        .iter(world)
        .find_map(|(entity, control)| {
            (control.id == id && control.request_id == request).then_some(entity)
        })
}

/// Waits for a list other than `last` with Ari on it and returns its request.
fn next_list(client: &mut Client, last: Option<u64>) -> TestResult<Option<u64>> {
    let end = Instant::now() + DEADLINE;
    loop {
        client.app.update();
        let request = client
            .app
            .world()
            .non_send::<HostOwner>()
            .selection
            .pending()
            .map(|request| request.id);
        if request.is_some()
            && request != last
            && picker(&mut client.app, "selection.row.0").is_some()
        {
            client.shown("Ari on the list", |app| picker(app, "selection.row.0"))?;
            return Ok(request);
        }
        if Instant::now() >= end {
            let owner = client.app.world().non_send::<HostOwner>();
            return Err(format!("the character list is lost: {}", owner.status).into());
        }
        choose_topology(client)?;
        std::thread::yield_now();
    }
}

/// Opens "Więcej opcji" of the list and clicks the button there.
fn click_option(client: &mut Client, id: &str) -> TestResult {
    client.click("Więcej opcji", |app| picker(app, "selection.more"))?;
    client.click(id, |app| picker(app, id))
}

fn click_caption(client: &mut Client, caption: &str) -> TestResult {
    client.click_scrolled(caption, |app| button_captioned(app, caption))
}

fn reads(client: &mut Client, part: &str) -> TestResult {
    client.wait(part, |app| {
        let world = app.world_mut();
        world
            .query::<(&Text, &InheritedVisibility, &ComputedNode)>()
            .iter(world)
            .any(|(text, visible, node)| {
                text.0.contains(part) && visible.get() && node.size().y > 0.
            })
    })
}

fn asked(mock: &MockPlatform, request: &str) -> TestResult<usize> {
    let authority = mock.authority.lock().map_err(|_| "the Platform stopped")?;
    Ok(authority
        .requests
        .iter()
        .filter(|line| line.starts_with(request))
        .count())
}

#[test]
fn every_way_out_of_the_character_list_leads_back_and_the_game_login_signs_in_again() -> TestResult
{
    with_recorded_browser(|root| {
        let mock = MockPlatform::start()?;
        let game = Stack::start_training()?;
        let saved = LoginSettings {
            platform_url: mock.base.clone(),
            character_id: String::new(),
            ..settings(&game, &game)
        };
        let answer = game.config().open_browser;
        let mut client = login_screen(root, &saved)?;
        click_login(&mut client)?;
        let page = sign_in_page(&mut client, root)?;
        assert!(page.contains(GAME_SCOPE), "{page}");
        assert!(answer(&page));
        let list = next_list(&mut client, None)?;

        click_option(&mut client, "selection.create")?;
        let page = sign_in_page(&mut client, root)?;
        assert_eq!(page, format!("{}account/characters/create", mock.base));
        let list = next_list(&mut client, list)?;

        click_option(&mut client, "selection.refresh")?;
        let list = next_list(&mut client, list)?;

        click_option(&mut client, "selection.account")?;
        let page = sign_in_page(&mut client, root)?;
        assert!(page.contains(SERVICES_SCOPE), "{page}");
        assert!(answer(&page));
        reads(&mut client, "Account Services")?;
        assert_eq!(asked(&mock, AUCTIONS)?, 1);

        click_caption(&mut client, "Premium")?;
        reads(&mut client, "Premium overview")?;
        reads(&mut client, "Private channels")?;
        click_caption(&mut client, "Back")?;
        reads(&mut client, "Account Services")?;

        click_caption(&mut client, "Get Oteryn coins")?;
        reads(&mut client, "Refresh prices and balance")?;
        click_caption(&mut client, "Back")?;
        reads(&mut client, "Account Services")?;

        click_caption(&mut client, "Auction history")?;
        reads(&mut client, "Ari · level 100 · North · Sold")?;
        click_caption(&mut client, "Back")?;

        // The sign-in of the account window does not open the game.
        let page = sign_in_page(&mut client, root)?;
        assert!(page.contains(GAME_SCOPE), "{page}");
        assert_eq!(asked(&mock, TICKET)?, 0);
        assert!(answer(&page));
        next_list(&mut client, list)?;
        client.click("Wejdź do gry", |app| picker(app, "selection.play"))?;
        wait_playing(&mut client)?;
        assert_eq!(asked(&mock, TICKET)?, 1);
        let requests = game.requests();
        let admission = requests
            .iter()
            .find(|line| line.starts_with(ADMISSION))
            .ok_or("no admission")?;
        assert!(admission.contains(ARI), "{admission}");
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        game.finish();
        Ok(())
    })
}
