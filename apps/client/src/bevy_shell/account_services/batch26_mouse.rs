//! The account services over the whole client with the player's mouse and keyboard, against the
//! local mock Platform.
use super::{Body, Root};
use crate::{
    account_services::test_server::{
        CHARACTER, DESTINATION, MockPlatform, SECOND_CHARACTER,
        coins::{EventKind, PACKAGE},
        test_thread,
    },
    bevy_shell::{
        click_harness::{
            Client, SIZES, TestResult, options_page::named, player_keys::button_captioned,
        },
        owner::HostOwner,
    },
};
use bevy::{prelude::*, text::EditableText};
use oteryn_foundation::CancellationToken;
use oteryn_platform_client::native_login::bazaar::BazaarCommand;
use std::{
    sync::{Arc, Mutex},
    thread::JoinHandle,
};

type Worker = JoinHandle<Result<(), String>>;

struct Desk {
    client: Client,
    mock: Arc<MockPlatform>,
    config: crate::NativeLoginConfig,
    /// The checkout pages the client asked the browser for; the browser itself is not started.
    pages: Arc<Mutex<Vec<String>>>,
    seen: u64,
}

impl Desk {
    fn new() -> TestResult<Self> {
        let mut config = crate::NativeLoginConfig::from_env(|key| match key {
            "OTERYN_PLATFORM_URL" | "OTERYN_GATEWAY_URL" => Some("https://localhost:1".into()),
            "OTERYN_OAUTH_CLIENT_ID" => Some("test-client".into()),
            "OTERYN_DEV_ROOT" => Some("/tmp/unused-commerce-test-root".into()),
            _ => None,
        })?
        .ok_or("config")?;
        let pages = Arc::new(Mutex::new(Vec::new()));
        let browser = pages.clone();
        config.open_browser = Arc::new(move |url| {
            if let Ok(mut pages) = browser.lock() {
                pages.push(url.to_owned());
            }
            true
        });
        let client = Client::new(SIZES[0], |owner, _| {
            owner.services.configure(&mut config);
            Ok(())
        })?;
        Ok(Self {
            client,
            mock: Arc::new(MockPlatform::start()?),
            config,
            pages,
            seen: 0,
        })
    }

    /// Opens Account Services with a new sign-in and nothing kept from an earlier visit.
    fn visit(&mut self) -> TestResult<Worker> {
        let platform = self.mock.client()?;
        let token = self.mock.token(&platform)?;
        let (mock, config) = (self.mock.clone(), self.config.clone());
        let worker = std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                mock.runtime
                    .block_on(crate::account_services::run(
                        &platform,
                        &token,
                        &config,
                        &mut Default::default(),
                        CancellationToken::new(),
                    ))
                    .map_err(|error| format!("{error:?}"))
            })?;
        self.answered()?;
        Ok(worker)
    }

    /// Waits for the page that answers the last click.
    fn answered(&mut self) -> TestResult {
        let seen = self.seen;
        let mut next = seen;
        self.client.wait("the next account page", |app| {
            let owner = app.world().non_send::<HostOwner>();
            next = owner.services.pending().map_or(seen, |page| page.id);
            next != seen
        })?;
        self.seen = next;
        Ok(())
    }

    fn click(&mut self, name: &str) -> TestResult {
        self.client.option_click(name)
    }

    /// Clicks a control that asks the Platform, and waits for the page with the answer.
    fn ask(&mut self, name: &str) -> TestResult {
        self.click(name)?;
        self.answered()
    }

    /// Types over the field that holds this text.
    fn fill(&mut self, old: &str, new: &str) -> TestResult {
        let world = self.client.app.world_mut();
        let field = world
            .query::<(Entity, &EditableText)>()
            .iter(world)
            .filter(|(_, text)| text.value() == old)
            .map(|(field, _)| field)
            .find(|field| {
                let mut above = Some(*field);
                while let Some(entity) = above {
                    if world.get::<Root>(entity).is_some() {
                        return true;
                    }
                    above = world.get::<ChildOf>(entity).map(ChildOf::parent);
                }
                false
            })
            .ok_or_else(|| format!("no field with {old:?}"))?;
        self.client.option_type(old, move |_| Some(field), new)
    }

    fn says(&mut self, part: &str) -> TestResult {
        let world = self.client.app.world_mut();
        let body = world.query_filtered::<&Text, With<Body>>().single(world)?;
        if body.0.contains(part) {
            Ok(())
        } else {
            Err(format!("{part:?} is not in {:?}", body.0).into())
        }
    }

    fn reads(&mut self, part: &str) -> TestResult {
        self.client.wait(part, |app| {
            let world = app.world_mut();
            world
                .query::<(&Text, &InheritedVisibility)>()
                .iter(world)
                .any(|(text, visibility)| visibility.get() && text.0.contains(part))
        })
    }

    fn back(&mut self) -> TestResult {
        self.client
            .click("Back", |app| button_captioned(app, "Back"))
    }

    fn close(&mut self, worker: Worker) -> TestResult {
        self.back()?;
        self.client
            .wait("Account Services closed", |_| worker.is_finished())?;
        worker.join().map_err(|_| "the account worker panicked")??;
        Ok(())
    }

    /// The bodies of the requests that began with this line.
    fn requests(&self, start: &str) -> TestResult<Vec<String>> {
        let state = self.mock.authority.lock().map_err(|_| "authority")?;
        Ok(state
            .requests
            .iter()
            .filter(|request| request.starts_with(start))
            .filter_map(|request| request.split_once("\r\n\r\n"))
            .map(|(_, body)| body.to_owned())
            .collect())
    }
}

const COMMANDS: &str = "POST /api/v1/native-account/bazaar/commands ";
const QUOTES: &str = "POST /api/v1/native-account/bazaar/transfer-quotes ";
const ORDERS: &str = "POST /api/v1/native-account/coin-purchases/orders ";

#[test]
fn the_clicked_second_character_is_listed_and_transferred_only_after_confirm() -> TestResult {
    test_thread(|| {
        let mut desk = Desk::new()?;
        {
            let mut state = desk.mock.authority.lock().map_err(|_| "authority")?;
            state.second_character = true;
            state.in_guild = true;
        }
        let worker = desk.visit()?;
        let bea = format!("account.character.{SECOND_CHARACTER}");
        let south = format!("account.transfer.{DESTINATION}");

        // A blocked transfer shows the Platform's reason and cannot be confirmed.
        desk.click(&bea)?;
        desk.reads("Selected character: Bea")?;
        desk.ask(&south)?;
        let quotes = desk.requests(QUOTES)?;
        assert!(
            quotes.len() == 1 && quotes[0].contains(SECOND_CHARACTER),
            "{quotes:?}"
        );
        desk.says("Transfer Bea → South: 50 coins")?;
        desk.says("Leave the guild")?;
        assert!(named(&mut desk.client.app, "account.transfer.confirm").is_none());

        // The listing: Cancel sends nothing, Confirm sends the clicked character once.
        desk.mock
            .authority
            .lock()
            .map_err(|_| "authority")?
            .in_guild = false;
        desk.click(&format!("account.character.{CHARACTER}"))?;
        desk.reads("Selected character: Ari")?;
        desk.click(&bea)?;
        desk.reads("Selected character: Bea")?;
        desk.fill("1", "19")?;
        desk.fill("24", "48")?;
        desk.click("account.sell")?;
        desk.reads("List Bea for 48 hours with a minimum bid of 19 coins?")?;
        desk.click("commerce.cancel")?;
        desk.client.wait("the question closed", |app| {
            named(app, "commerce.confirm").is_none()
        })?;
        assert!(desk.requests(COMMANDS)?.is_empty());
        desk.click("account.sell")?;
        desk.ask("commerce.confirm")?;
        desk.says("Operation committed by the service authority.")?;
        assert_eq!(desk.requests(COMMANDS)?.len(), 1);

        // The transfer of the same character, for the price of the quote.
        desk.click(&bea)?;
        desk.ask(&south)?;
        desk.says("Transfer Bea → South: 50 coins")?;
        desk.click("account.transfer.confirm")?;
        desk.click("commerce.cancel")?;
        desk.client.wait("the question closed", |app| {
            named(app, "commerce.confirm").is_none()
        })?;
        assert_eq!(desk.requests(COMMANDS)?.len(), 1);
        desk.click("account.transfer.confirm")?;
        desk.ask("commerce.confirm")?;
        desk.says("Operation committed by the service authority.")?;
        assert_eq!(desk.requests(COMMANDS)?.len(), 2);
        let quotes = desk.requests(QUOTES)?;
        assert!(
            quotes.len() == 2 && quotes[1].contains(SECOND_CHARACTER),
            "{quotes:?}"
        );
        {
            let state = desk.mock.authority.lock().map_err(|_| "authority")?;
            assert!(state.commands.values().any(|(request, _)| matches!(
                &request.command,
                BazaarCommand::Sell { character_id, minimum_bid: 19, duration_hours: 48 }
                    if character_id == SECOND_CHARACTER
            )));
            assert!(
                state
                    .commands
                    .values()
                    .any(|(request, _)| matches!(&request.command, BazaarCommand::Transfer { .. }))
            );
            assert_eq!(state.effects, 2);
        }
        desk.close(worker)
    })
}

#[test]
fn a_waiting_coin_order_is_paid_after_a_restart_without_a_second_order() -> TestResult {
    test_thread(|| {
        let mut desk = Desk::new()?;
        let package = format!("coin.package.{PACKAGE}");
        let worker = desk.visit()?;
        desk.ask("account.coins")?;
        desk.click(&package)?;
        desk.reads("Buy 100 coins for")?;
        desk.click("commerce.cancel")?;
        desk.client.wait("the question closed", |app| {
            named(app, "commerce.confirm").is_none()
        })?;
        assert!(desk.requests(ORDERS)?.is_empty());
        desk.click(&package)?;
        desk.ask("commerce.confirm")?;
        assert_eq!(desk.requests(ORDERS)?.len(), 1);
        let order = desk
            .mock
            .with_coins(|coins| coins.orders.values().next().map(|(_, order)| order.clone()))?
            .ok_or("no order")?;
        let page = order
            .checkout_url
            .as_ref()
            .ok_or("checkout page")?
            .as_str()
            .to_owned();
        assert_eq!(
            *desk.pages.lock().map_err(|_| "pages")?,
            std::slice::from_ref(&page)
        );
        desk.back()?;
        desk.answered()?;
        desk.close(worker)?;

        // The next start of the shop knows nothing of the order but what the Platform lists.
        let worker = desk.visit()?;
        desk.ask("account.coins")?;
        desk.ask("coin.checkout")?;
        assert_eq!(
            *desk.pages.lock().map_err(|_| "pages")?,
            [page.clone(), page]
        );
        assert_eq!(desk.requests(ORDERS)?.len(), 1);
        let (body, signature) = desk.mock.signed_event(&order, EventKind::Paid)?;
        assert_eq!(desk.mock.webhook(&body, &signature)?, 200);
        desk.ask("coin.status")?;
        desk.says("Paid, 100 coins")?;
        desk.says("Balance: 1100 coins.")?;
        assert!(named(&mut desk.client.app, "coin.checkout").is_none());
        assert_eq!(
            desk.mock
                .with_coins(|coins| (coins.creations, coins.credits))?,
            (1, 1)
        );
        desk.back()?;
        desk.answered()?;
        desk.close(worker)
    })
}
