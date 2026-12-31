//! A15: token exchange, weight-limited shopping, a full backpack at the bank, the postman's talk
//! and an NPC that already serves eight customers.
use super::*;
use full_row_a05::{assert_silent, conversation_after, greet, open_shop, send_talk, window_after};
use full_row_a12::require;
use full_row_a14::{Steps, logout};
use full_row_e08::carried_count;
use oteryn_dev_client::{DevClientSession, EntityRef, SessionEvent};
use oteryn_protocol_oteryn::item_view::{
    ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome, WorldTilePosition,
};
use oteryn_protocol_oteryn::npc_service::{
    self as npc, NpcIntentDisposition as Disposition, NpcTradeSide,
};
use std::num::NonZeroU32;

const ROW: &str = "A15.full";
const JORGE: &str = "oteryn:npc.jorge";
const SAM: &str = "oteryn:npc.sam";
const KEVIN: &str = "oteryn:npc.kevin";
const BENJAMIN: &str = "oteryn:npc.benjamin";
const NAJI: &str = "oteryn:npc.naji";

const RAID_TOKEN: u32 = 19083;
const ABACUS: u32 = 19151;
const TOKEN_PRICE: u32 = 20;
const NO_TOKENS: &str = "You need 20 Silver Raid Tokens for this exchange.";

// A stackable ware: its weight fills the character long before its stacks fill the backpack.
const THROWING_KNIFE: u32 = 3298;
const BACKPACK_SLOTS: usize = 20;

const PARCEL: u32 = 3503;
const LABEL: u32 = 3507;
const PARCEL_PRICE: u32 = 15;
const LABEL_PRICE: u32 = 1;

const JOIN_OFFER: &str = "Our post officers earn their rank. Would you like to join?";
const FIRST_TASK: &str = "Will you do some work to prove yourself?";
const TASK_GIVEN: &str =
    "Come back and ask me about your mission once you have travelled all four routes.";

/// Neighbouring shopkeepers: one player can talk with both from the same tile. The first NPC gets
/// the eight customers. The row uses the first pair whose shop has room for nine players.
const NEIGHBOURS: [(&str, &str); 3] = [
    ("oteryn:npc.bezil", "oteryn:npc.nezil"),
    ("oteryn:npc.perac", "oteryn:npc.legola"),
    ("oteryn:npc.jimbin", "oteryn:npc.maryza"),
];
/// The ninth player is the last one.
const CROWD: [&str; 9] = [
    "NODE_BOOT_C19B_SORCERER_ACCOUNT",
    "NODE_BOOT_C19B_PALADIN_ACCOUNT",
    "NODE_BOOT_C19B_KNIGHT_ACCOUNT",
    "NODE_BOOT_C19B_MONK_ACCOUNT",
    "NODE_BOOT_E04_FIRST_ACCOUNT",
    "NODE_BOOT_E04_SECOND_ACCOUNT",
    "NODE_BOOT_E05_SELLER_ACCOUNT",
    "NODE_BOOT_E05_BUYER_ACCOUNT",
    "NODE_BOOT_C19B_DRUID_ACCOUNT",
];

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let mut steps = Steps::new(ROW);
    customer_journey(&mut steps, clients).await;
    crowd_journey(&mut steps, clients).await;
    steps.finish("token-exchange-weight-bank-postman-crowd", started);
}

const CUSTOMER_STEPS: &[&str] = &[
    "exchange-without-tokens-refused",
    "exchange-takes-exact-tokens",
    "exchanged-item-after-relog",
    "weight-limits-purchase",
    "sell-back-exact",
    "postman-gives-first-task",
    "postman-remembers-after-relog",
    "parcel-and-label-exact-price",
    "full-backpack-refuses-purchase",
    "withdrawal-without-room-refused",
    "withdrawal-after-making-room",
];

async fn customer_journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    let identity = steps
        .check("customer-setup", 60, async {
            let identity =
                character_prep::dedicated_character(clients, "NODE_BOOT_C19B_DRUID_ACCOUNT")
                    .await?;
            character_prep::declare_seeded(
                ROW,
                "one character with bank gold, moved next to each NPC, and twenty silver raid tokens",
                "the talks, purchases and refusals are what the row plays",
            );
            // A character that has not entered the World yet gets its first save here.
            let scope = identity.clients(clients);
            let mut first = connect_character(&scope, 0xa3, 0).await?;
            harness_support::seed_logout(&mut first).await?;
            drop(first);
            wait_character_released(&scope, 0).await?;
            full_row_e06::deposit_bank_gold(&scope, 0, ROW, 50_000).await?;
            Ok(identity)
        })
        .await;
    let Some(identity) = identity else {
        steps.blocked(CUSTOMER_STEPS, "customer-setup");
        return;
    };
    let clients = &identity.clients(clients);
    exchange_steps(steps, clients).await;
    weight_steps(steps, clients).await;
    postman_steps(steps, clients).await;
    full_backpack_steps(steps, clients).await;
}

async fn exchange_steps(steps: &mut Steps, clients: &SeamClients<'_>) {
    let refused = steps
        .check("exchange-without-tokens-refused", 60, async {
            beside(clients, JORGE, 55, async |client, actor| {
                let token = reference(RAID_TOKEN)?;
                let replica = reference(ABACUS)?;
                let before = carried_count(client, replica);
                require(carried_count(client, token) == 0, "tokens already carried")?;
                greet(client, actor).await?;
                ask(client, actor, "souvenir").await?;
                // The refusal is the NPC's own line: the reply is Rejected and Jorge says why.
                let lines = say(client, actor, "abacus", Disposition::Rejected).await?;
                require(lines == [NO_TOKENS], &lines)?;
                npc_sweep::balances(client).await?;
                require(
                    carried_count(client, replica) == before,
                    "a refused exchange handed out the item",
                )?;
                // Granted items show up at the next login.
                character_prep::grant_item(client, RAID_TOKEN, TOKEN_PRICE).await?;
                Ok(before)
            })
            .await
        })
        .await;
    let Some(before) = refused else {
        steps.blocked(
            &["exchange-takes-exact-tokens", "exchanged-item-after-relog"],
            "exchange-without-tokens-refused",
        );
        return;
    };
    let exchanged = steps
        .check("exchange-takes-exact-tokens", 60, async {
            beside(clients, JORGE, 55, async |client, actor| {
                let token = reference(RAID_TOKEN)?;
                let replica = reference(ABACUS)?;
                let gold = total_gold(client).await?;
                let held = carried_count(client, token);
                require(held == u64::from(TOKEN_PRICE), held)?;
                greet(client, actor).await?;
                ask(client, actor, "souvenir").await?;
                require(
                    carried_count(client, token) == held,
                    "the offer alone took tokens",
                )?;
                ask(client, actor, "abacus").await?;
                await_count(client, replica, before + 1).await?;
                await_count(client, token, 0).await?;
                require(
                    total_gold(client).await? == gold,
                    "the exchange also cost gold",
                )
            })
            .await
        })
        .await;
    if exchanged.is_none() {
        steps.blocked(
            &["exchanged-item-after-relog"],
            "exchange-takes-exact-tokens",
        );
        return;
    }
    steps
        .check("exchanged-item-after-relog", 30, async {
            let mut client = connect_character(clients, 0xa4, 0).await?;
            let held = (
                carried_count(&client, reference(ABACUS)?),
                carried_count(&client, reference(RAID_TOKEN)?),
            );
            logout(&mut client, clients).await?;
            require(held == (before + 1, 0), held)
        })
        .await;
}

async fn weight_steps(steps: &mut Steps, clients: &SeamClients<'_>) {
    let bought = steps
        .check("weight-limits-purchase", 80, async {
            beside(clients, SAM, 75, async |client, actor| {
                let knife = reference(THROWING_KNIFE)?;
                let mut shop = Shop::open(client, actor).await?;
                let (bought, refused) = shop.buy_until_refused(client, knife, 100).await?;
                let used = client.inventory().ok_or("inventory absent")?.entries.len();
                // A free slot is left, so it was the weight that stopped the last single knife.
                require(
                    bought > 0 && refused > 0 && used < BACKPACK_SLOTS,
                    (bought, refused, used),
                )?;
                Ok(bought)
            })
            .await
        })
        .await;
    let Some(bought) = bought else {
        steps.blocked(&["sell-back-exact"], "weight-limits-purchase");
        return;
    };
    steps
        .check("sell-back-exact", 80, async {
            beside(clients, SAM, 75, async |client, actor| {
                let knife = reference(THROWING_KNIFE)?;
                // The purchase is still there after the login of this visit.
                let held = carried_count(client, knife);
                require(held >= u64::from(bought), (held, bought))?;
                let mut shop = Shop::open(client, actor).await?;
                let mut left = bought;
                while left > 0 {
                    let part = left.min(100);
                    require(
                        shop.trade(client, knife, NpcTradeSide::Sell, part).await?,
                        "the shop refused its own offer to buy",
                    )?;
                    left -= part;
                }
                Ok(())
            })
            .await
        })
        .await;
}

async fn postman_steps(steps: &mut Steps, clients: &SeamClients<'_>) {
    let started = steps
        .check("postman-gives-first-task", 60, async {
            beside(clients, KEVIN, 55, async |client, actor| {
                greet(client, actor).await?;
                let offer = ask(client, actor, "mission").await?;
                require(offer == [JOIN_OFFER], &offer)?;
                let mut answers = Vec::new();
                for _ in 0..7 {
                    answers.push(ask(client, actor, "yes").await?);
                }
                require(
                    answers.first().is_some_and(|lines| *lines == [FIRST_TASK])
                        && answers.last().is_some_and(|lines| *lines == [TASK_GIVEN])
                        && answers.iter().all(|lines| !lines.is_empty()),
                    &answers,
                )
            })
            .await
        })
        .await;
    if started.is_none() {
        steps.blocked(
            &["postman-remembers-after-relog"],
            "postman-gives-first-task",
        );
        return;
    }
    steps
        .check("postman-remembers-after-relog", 60, async {
            beside(clients, KEVIN, 55, async |client, actor| {
                greet(client, actor).await?;
                let mission = send_talk(client, actor, "mission", Disposition::Ok).await?;
                pause(client).await?;
                // The farewell comes after every answer to the question.
                send_talk(client, actor, "bye", Disposition::Ok).await?;
                let mut lines = Vec::new();
                character_prep::await_state(client, "the postman's farewell", |_, events| {
                    for event in events {
                        if let SessionEvent::NpcConversation(delta) = event
                            && delta.server_sequence > mission
                        {
                            lines.extend(delta.value.lines);
                            if delta.value.open.is_none() {
                                return Some(());
                            }
                        }
                    }
                    None
                })
                .await?;
                require(!lines.iter().any(|line| line == JOIN_OFFER), &lines)
            })
            .await
        })
        .await;
}

async fn full_backpack_steps(steps: &mut Steps, clients: &SeamClients<'_>) {
    let posted = steps
        .check("parcel-and-label-exact-price", 60, async {
            beside(clients, BENJAMIN, 55, async |client, actor| {
                let mut shop = Shop::open(client, actor).await?;
                for (id, price) in [(PARCEL, PARCEL_PRICE), (LABEL, LABEL_PRICE)] {
                    let definition = reference(id)?;
                    let shown = shop.price(definition, NpcTradeSide::Buy)?;
                    require(shown == price, (id, shown))?;
                    require(
                        shop.trade(client, definition, NpcTradeSide::Buy, 1).await?,
                        "one postal item was refused",
                    )?;
                }
                Ok(())
            })
            .await
        })
        .await;
    if posted.is_none() {
        steps.blocked(&CUSTOMER_STEPS[8..], "parcel-and-label-exact-price");
        return;
    }
    let filled = steps
        .check("full-backpack-refuses-purchase", 60, async {
            beside(clients, BENJAMIN, 55, async |client, actor| {
                // Labels do not stack and weigh next to nothing, so only the slots run out.
                let mut shop = Shop::open(client, actor).await?;
                let (bought, refused) = shop
                    .buy_until_refused(client, reference(LABEL)?, 16)
                    .await?;
                require(bought > 0 && refused > 0, (bought, refused))
            })
            .await
        })
        .await;
    if filled.is_none() {
        steps.blocked(&CUSTOMER_STEPS[9..], "full-backpack-refuses-purchase");
        return;
    }
    let refused = steps
        .check("withdrawal-without-room-refused", 60, async {
            beside(clients, NAJI, 55, async |client, actor| {
                let amount = absent_coin(client)?;
                let before = npc_sweep::balances(client).await?;
                greet(client, actor).await?;
                let lines = withdraw(client, actor, amount).await?;
                require(
                    lines == ["There is not enough room in your backpack."],
                    &lines,
                )?;
                let after = npc_sweep::balances(client).await?;
                require(
                    (after.bank_gold, after.carried_gold)
                        == (before.bank_gold, before.carried_gold),
                    "a refused withdrawal moved gold",
                )
            })
            .await
        })
        .await;
    if refused.is_none() {
        steps.blocked(&CUSTOMER_STEPS[10..], "withdrawal-without-room-refused");
        return;
    }
    steps
        .check("withdrawal-after-making-room", 60, async {
            beside(clients, NAJI, 55, async |client, _| {
                let amount = absent_coin(client)?;
                let label = reference(LABEL)?;
                let held = carried_count(client, label);
                let item = full_row_e09::item(client, label)?;
                let ground = client.world_spatial().actor_position;
                let (moved, _, _) = character_prep::move_item_unless_busy(
                    client,
                    &ItemMoveIntent {
                        source: item.handle,
                        destination: ItemMoveDestination::Ground(WorldTilePosition {
                            x: ground.x,
                            y: ground.y,
                            floor: ground.floor,
                        }),
                    },
                )
                .await?;
                require(moved.outcome == ItemMoveOutcome::Moved, &moved)?;
                await_count(client, label, held.saturating_sub(1)).await?;
                let before = npc_sweep::balances(client).await?;
                // The banker may have walked on while the player made room.
                let actor = engage(clients, client, NAJI).await?;
                let lines = withdraw(client, actor, amount).await?;
                require(
                    lines == [format!("You have withdrawn {amount} gold.")],
                    &lines,
                )?;
                let after = npc_sweep::balances(client).await?;
                require(
                    before.bank_gold.checked_sub(amount) == Some(after.bank_gold)
                        && before.carried_gold + amount == after.carried_gold,
                    (
                        before.bank_gold,
                        after.bank_gold,
                        before.carried_gold,
                        after.carried_gold,
                    ),
                )
            })
            .await
        })
        .await;
}

/// One coin of a kind the character does not carry: it can join no stack and needs its own slot.
fn absent_coin(client: &DevClientSession) -> TestResult<u64> {
    for (id, value) in [(3031, 1), (3035, 100), (3043, 10_000)] {
        if carried_count(client, reference(id)?) == 0 {
            return Ok(value);
        }
    }
    Err("the character carries every kind of coin".into())
}

async fn withdraw(
    client: &mut DevClientSession,
    actor: EntityRef,
    amount: u64,
) -> TestResult<Vec<String>> {
    let prompt = ask(client, actor, &format!("withdraw {amount} gold")).await?;
    require(
        prompt == [format!("Do you want to withdraw {amount} gold?")],
        &prompt,
    )?;
    ask(client, actor, "yes").await
}

/// Stand next to one NPC, act, and leave the World again.
async fn beside<T>(
    clients: &SeamClients<'_>,
    key: &str,
    seconds: u64,
    act: impl AsyncFnOnce(&mut DevClientSession, EntityRef) -> TestResult<T>,
) -> TestResult<T> {
    let metadata = served_walk(&std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?)?;
    let world = full_e2ef7::qualification_world(clients)?;
    let definition = metadata
        .npcs
        .npcs
        .iter()
        .find(|entry| entry.key == key)
        .ok_or("NPC missing from bundle")?;
    let mut fixture = character_prep::PositionFixture::new(ROW, 0);
    character_prep::from_npc_fixture(
        clients,
        &mut fixture,
        key,
        Duration::from_secs(seconds),
        async |mut client| {
            let result = async {
                let actor = client_row_e02::approach(&mut client, world, definition).await?;
                act(&mut client, actor).await
            }
            .await;
            let closed = harness_support::seed_logout(&mut client).await;
            let value = result?;
            closed?;
            Ok(value)
        },
    )
    .await
}

fn reference(id: u32) -> TestResult<NonZeroU32> {
    provisioning::item_reference(&provisioning::item_index()?, id)
}

/// Stay under the four talks per second that the server accepts.
async fn pause(client: &mut DevClientSession) -> TestResult {
    client.service_liveness(Duration::from_millis(350)).await?;
    Ok(())
}

pub(super) async fn ask(
    client: &mut DevClientSession,
    actor: EntityRef,
    text: &str,
) -> TestResult<Vec<String>> {
    say(client, actor, text, Disposition::Ok).await
}

/// Say `text` to the NPC, whose answer must be `expected`.
async fn say(
    client: &mut DevClientSession,
    actor: EntityRef,
    text: &str,
    expected: Disposition,
) -> TestResult<Vec<String>> {
    let mut limited = 0;
    let sequence = loop {
        pause(client).await?;
        match send_talk(client, actor, text, expected).await {
            Ok(sequence) => break sequence,
            // The talk limit drops the phrase before the NPC hears it; a player says it again.
            Err(error) if limited < 5 && error.to_string().contains("RateLimited") => {
                limited += 1;
                client
                    .service_liveness(Duration::from_millis(1_100))
                    .await?;
            }
            Err(error) => return Err(error),
        }
    };
    Ok(conversation_after(client, sequence).await?.lines)
}

async fn total_gold(client: &mut DevClientSession) -> TestResult<u64> {
    let held = npc_sweep::balances(client).await?;
    Ok(held.bank_gold + held.carried_gold)
}

async fn await_count(
    client: &mut DevClientSession,
    definition: NonZeroU32,
    expected: u64,
) -> TestResult {
    let mut last = 0;
    let seen = character_prep::await_state(client, "the changed item count", |client, _| {
        last = carried_count(client, definition);
        (last == expected).then_some(())
    })
    .await;
    seen.map_err(|error| format!("{error}; item {definition}: {last}, expected {expected}").into())
}

/// The shop window that the player sees, kept current across trades.
struct Shop {
    actor: EntityRef,
    window: npc::NpcTradeWindow,
}

impl Shop {
    async fn open(client: &mut DevClientSession, actor: EntityRef) -> TestResult<Self> {
        let window = open_shop(client, actor).await?;
        Ok(Self { actor, window })
    }

    fn offer(
        &self,
        definition: NonZeroU32,
        side: NpcTradeSide,
    ) -> TestResult<(usize, npc::NpcOffer)> {
        self.window
            .offers
            .iter()
            .enumerate()
            .find(|(_, offer)| {
                offer.item_definition_ref == definition.get()
                    && offer.side == side
                    && offer.count == 1
            })
            .map(|(index, offer)| (index, *offer))
            .ok_or_else(|| format!("no {side:?} offer for item {definition}").into())
    }

    fn price(&self, definition: NonZeroU32, side: NpcTradeSide) -> TestResult<u32> {
        Ok(self.offer(definition, side)?.1.unit_price)
    }

    /// Trade once. `true`: exactly `quantity` items and their shown price changed hands.
    /// `false`: the shop refused and neither gold nor items changed.
    async fn trade(
        &mut self,
        client: &mut DevClientSession,
        definition: NonZeroU32,
        side: NpcTradeSide,
        quantity: u32,
    ) -> TestResult<bool> {
        let gold = total_gold(client).await?;
        let held = carried_count(client, definition);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        let (accepted, price) = loop {
            let (_, revision) = self.window.open.ok_or("the shop window closed")?;
            let (index, offer) = self.offer(definition, side)?;
            let payload = npc::encode_npc_trade_intent(&npc::NpcTradeIntent {
                npc_actor: self.actor,
                catalogue_revision: revision,
                offer_index: u32::try_from(index)?,
                quantity,
                side,
                expected_unit_price: offer.unit_price,
            })
            .map_err(|error| format!("trade encode: {error:?}"))?;
            let reply = character_prep::command_unless_busy(
                client,
                npc::CAPABILITY_NPC_SERVICE_V1,
                npc::COMMAND_TYPE_NPC_TRADE_INTENT,
                &payload,
            )
            .await?;
            match npc::decode_npc_intent_result(&reply.payload) {
                Ok(Disposition::Ok) => break (true, offer.unit_price),
                Ok(Disposition::Rejected) => break (false, offer.unit_price),
                Ok(Disposition::RateLimited) if tokio::time::Instant::now() < deadline => {
                    client
                        .service_liveness(Duration::from_millis(1_100))
                        .await?;
                }
                // The server answers an outdated window with the current one.
                Ok(Disposition::Stale) if tokio::time::Instant::now() < deadline => {
                    self.window = window_after(client, reply.server_sequence).await?;
                }
                other => {
                    return Err(format!("{side:?} {quantity} of {definition}: {other:?}").into());
                }
            }
        };
        let units = u64::from(quantity);
        let value = units * u64::from(price);
        let (expected_items, expected_gold) = match (accepted, side) {
            (false, _) => (Some(held), Some(gold)),
            (true, NpcTradeSide::Buy) => (held.checked_add(units), gold.checked_sub(value)),
            (true, _) => (held.checked_sub(units), gold.checked_add(value)),
        };
        await_count(
            client,
            definition,
            expected_items.ok_or("more items sold than carried")?,
        )
        .await?;
        let after = total_gold(client).await?;
        require(
            Some(after) == expected_gold,
            (side, quantity, price, accepted, gold, after),
        )?;
        Ok(accepted)
    }

    /// Buy ever smaller amounts until one single item is refused. Returns bought and refused.
    async fn buy_until_refused(
        &mut self,
        client: &mut DevClientSession,
        definition: NonZeroU32,
        first: u32,
    ) -> TestResult<(u32, u32)> {
        let (mut quantity, mut bought, mut refusals) = (first, 0, 0);
        while quantity > 0 {
            if self
                .trade(client, definition, NpcTradeSide::Buy, quantity)
                .await?
            {
                bought += quantity;
            } else {
                refusals += 1;
                quantity /= 2;
            }
        }
        Ok((bought, refusals))
    }
}

const CROWD_STEPS: &[&str] = &[
    "eight-customers-served",
    "ninth-greeting-refused-earlier-talk-kept",
    "greeting-served-after-one-leaves",
];

async fn crowd_journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    let blank = vec![String::new(); CROWD.len()];
    let nobody = vec![[0; 16]; CROWD.len()];
    let crowd = steps
        .check("crowd-setup", 150, async {
            let slots = CROWD.into_iter().enumerate().collect::<Vec<_>>();
            let crowd = character_prep::dedicated_slots(
                &SeamClients {
                    accounts: &blank,
                    characters: &nobody,
                    ..*clients
                },
                &slots,
            )
            .await?;
            let scope = SeamClients {
                accounts: &crowd.0,
                characters: &crowd.1,
                ..*clients
            };
            character_prep::declare_seeded(
                ROW,
                "nine characters standing beside one shopkeeper",
                "one NPC must have as many customers as it can serve",
            );
            let (neighbours, spots) = crowd_spots(&scope)?;
            for (index, spot) in spots.into_iter().enumerate() {
                character_prep::place_released_character(
                    &scope,
                    index,
                    ROW,
                    spot,
                    "stand beside the shopkeeper",
                )
                .await?;
            }
            Ok((crowd, neighbours))
        })
        .await;
    let Some(((accounts, characters), neighbours)) = crowd else {
        steps.blocked(CROWD_STEPS, "crowd-setup");
        return;
    };
    let scope = SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let mut sessions = Vec::new();
    let entered = steps
        .check("crowd-admission", 90, async {
            for (tag, index) in (0xb0..).zip(0..CROWD.len()) {
                sessions.push(connect_character(&scope, tag, index).await?);
                serve_all(&mut sessions).await?;
            }
            Ok(())
        })
        .await;
    if entered.is_some() {
        crowd_talks(steps, &scope, &mut sessions, neighbours).await;
    } else {
        steps.blocked(CROWD_STEPS, "crowd-admission");
    }
    steps
        .check("crowd-leaves", 150, async {
            let mut failed = Vec::new();
            for client in &mut sessions {
                if let Err(error) = harness_support::seed_logout(client).await {
                    failed.push(error.to_string());
                }
            }
            sessions.clear();
            require(failed.is_empty(), &failed)?;
            for index in 0..CROWD.len() {
                character_prep::place_released_character(
                    &scope,
                    index,
                    ROW,
                    TOWN,
                    "back to the town",
                )
                .await?;
            }
            Ok(())
        })
        .await;
}

async fn crowd_talks(
    steps: &mut Steps,
    clients: &SeamClients<'_>,
    sessions: &mut [DevClientSession],
    (full_npc, prior_npc): (&str, &str),
) {
    let served = steps
        .check("eight-customers-served", 90, async {
            let mut full = None;
            for index in 0..sessions.len() - 1 {
                let actor = engage(clients, &mut sessions[index], full_npc).await?;
                require(*full.get_or_insert(actor) == actor, "two different NPCs")?;
                serve_all(sessions).await?;
            }
            full.ok_or_else(|| "nobody was served".into())
        })
        .await;
    let (Some(full), Some((ninth, customers))) = (served, sessions.split_last_mut()) else {
        steps.blocked(CROWD_STEPS.get(1..).unwrap_or_default(), CROWD_STEPS[0]);
        return;
    };
    let refused = steps
        .check(CROWD_STEPS[1], 40, async {
            let prior = engage(clients, ninth, prior_npc).await?;
            serve_all(customers).await?;
            pause(ninth).await?;
            let sequence = send_talk(ninth, full, "hi", Disposition::Rejected).await?;
            assert_silent(ninth, sequence).await?;
            // Without a second greeting, only the kept conversation answers this word.
            pause(ninth).await?;
            let sequence = send_talk(ninth, prior, "trade", Disposition::Ok).await?;
            let window = window_after(ninth, sequence).await?;
            require(
                window.open.is_some_and(|(owner, _)| owner == prior) && !window.offers.is_empty(),
                window.open,
            )
        })
        .await;
    if refused.is_none() {
        steps.blocked(&CROWD_STEPS[2..], CROWD_STEPS[1]);
        return;
    }
    steps
        .check(CROWD_STEPS[2], 30, async {
            serve_all(customers).await?;
            let leaving = customers.first_mut().ok_or("no customer")?;
            let sequence = send_talk(leaving, full, "bye", Disposition::Ok).await?;
            require(
                conversation_after(leaving, sequence).await?.open.is_none(),
                "the farewell kept the conversation",
            )?;
            pause(ninth).await?;
            greet(ninth, full).await
        })
        .await;
}

/// Follow the NPC to where it walks and open a conversation with it.
async fn engage(
    clients: &SeamClients<'_>,
    client: &mut DevClientSession,
    key: &str,
) -> TestResult<EntityRef> {
    let metadata = served_walk(&std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?)?;
    let world = full_e2ef7::qualification_world(clients)?;
    let definition = metadata
        .npcs
        .npcs
        .iter()
        .find(|entry| entry.key == key)
        .ok_or("NPC missing from bundle")?;
    let mut last = None;
    // The NPC may take one more step between the look and the greeting.
    for _ in 0..4 {
        let actor = npc_lookup::live_npc(client, world, definition).await?;
        match greet(client, actor).await {
            Ok(()) => return Ok(actor),
            Err(error) => last = Some(error),
        }
        pause(client).await?;
    }
    Err(last.unwrap_or_else(|| "the NPC was never greeted".into()))
}

async fn serve_all(sessions: &mut [DevClientSession]) -> TestResult {
    for client in sessions {
        client.service_liveness(Duration::from_millis(20)).await?;
        client.take_events();
    }
    Ok(())
}

/// A pair of neighbours and nine tiles beside the first one. The last tile also lies beside the
/// other NPC, and a player can walk between all of them.
fn crowd_spots(
    clients: &SeamClients<'_>,
) -> TestResult<((&'static str, &'static str), Vec<TilePos>)> {
    let metadata = served_walk(&std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?)?;
    let world = full_e2ef7::qualification_world(clients)?;
    let home = |key: &str| {
        let entry = metadata.npcs.npcs.iter().find(|entry| entry.key == key)?;
        let placement = entry.placements.first()?;
        Some(TilePos {
            x: placement.x,
            y: placement.y,
            floor: placement.floor,
        })
    };
    // Four tiles is the talk range. Three leave the NPC a step of its walk.
    for reach in [3, 4] {
        for (full, prior) in NEIGHBOURS {
            // The qualification world serves a part of the map, so some shops are not in it.
            let Some(homes) = home(full).zip(home(prior)) else {
                continue;
            };
            if let Some(spots) = shared_room(world, homes, reach) {
                return Ok(((full, prior), spots));
            }
        }
    }
    Err("no shop has room for nine players beside the shopkeeper".into())
}

fn shared_room(
    world: &BundleWorld,
    (full, prior): (TilePos, TilePos),
    reach: u16,
) -> Option<Vec<TilePos>> {
    let gap = |a: TilePos, b: TilePos| a.x.abs_diff(b.x).max(a.y.abs_diff(b.y));
    let around = (full.y - reach..=full.y + reach)
        .flat_map(|y| {
            (full.x - reach..=full.x + reach).map(move |x| TilePos {
                x,
                y,
                floor: full.floor,
            })
        })
        .filter(|&at| at != full && at != prior && world.enterable(at))
        .collect::<Vec<_>>();
    around.iter().find_map(|&ninth| {
        if ninth.floor != prior.floor || gap(ninth, prior) > reach {
            return None;
        }
        let reached = std::cell::RefCell::new(std::collections::BTreeSet::new());
        // No tile is the goal, so the search visits all of the shop that the ninth player reaches.
        let _ = route_avoiding(
            world,
            ninth,
            |_| false,
            |at| {
                let inside = at.floor == full.floor && gap(at, full) <= 2 * reach;
                if inside {
                    reached.borrow_mut().insert(at);
                }
                inside
            },
        );
        let reached = reached.into_inner();
        let mut spots = around
            .iter()
            .copied()
            .filter(|at| *at != ninth && reached.contains(at))
            .take(CROWD.len() - 1)
            .collect::<Vec<_>>();
        (spots.len() == CROWD.len() - 1).then(|| {
            spots.push(ninth);
            spots
        })
    })
}
