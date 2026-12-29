//! A05: NPC dialogue, range, shop quote and bank refusal over the native connection.
//! Each step takes a fresh session so one failure cannot change the next step's focus or limiter.
use super::*;
use oteryn_dev_client::{DevClientSession, EntityRef, SessionEvent};
use oteryn_protocol_oteryn::npc_service::{self as npc, NpcIntentDisposition as Disposition};

const SAM: &str = "oteryn:npc.sam";
const NAJI: &str = "oteryn:npc.naji";

#[derive(Clone, Copy)]
enum Step {
    TopicWithoutGreeting,
    UnknownTopic,
    StaleActor,
    TalkRate,
    OutOfRange,
    WalkAway,
    StaleQuote,
    PackedFunds,
    BankFunds,
    Wandering,
    TalkingStopsWander,
}

impl Step {
    const fn name(self) -> &'static str {
        match self {
            Self::TopicWithoutGreeting => "topic-before-greeting",
            Self::UnknownTopic => "unknown-topic",
            Self::StaleActor => "stale-npc-generation",
            Self::TalkRate => "talk-rate-limit",
            Self::OutOfRange => "greet-out-of-range",
            Self::WalkAway => "walk-away-from-shop",
            Self::StaleQuote => "stale-shop-price",
            Self::PackedFunds => "packed-buy-insufficient-funds",
            Self::BankFunds => "bank-insufficient-balance",
            Self::Wandering => "wanders-inside-home-radius",
            Self::TalkingStopsWander => "talk-pauses-wandering",
        }
    }

    const fn npc(self) -> &'static str {
        match self {
            Self::UnknownTopic | Self::BankFunds => NAJI,
            _ => SAM,
        }
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result = verdict::observe(journey(clients)).await;
    let (status, detail) = match result {
        Ok(detail) => ("PASS", detail),
        Err(error) => (
            "FAIL",
            error
                .to_string()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join("-"),
        ),
    };
    evidence(&format!(
        "e2e_all scenario=A05.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = served_walk(&bytes)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let catalogue = crate::content::NpcDataCatalogue::load(
        &content,
        std::ffi::OsStr::new("world"),
        crate::content::npc_catalogue_preproduction_limits(),
    )?;
    let model = catalogue.service_model_for_project()?;
    let book = oteryn_gameplay_npc::npc_talk::NpcTalkBook::from_model(&model);
    let walks = oteryn_gameplay_npc::npc_actor::NpcWalkBook::from_catalogue(&catalogue, &model)
        .map_err(|error| format!("NPC walk profiles: {error:?}"))?;
    let mut passes = Vec::new();
    let mut failures = Vec::new();
    let mut fixture = character_prep::PositionFixture::new("A05.full", 1);
    for step in [
        Step::TopicWithoutGreeting,
        Step::UnknownTopic,
        Step::StaleActor,
        Step::TalkRate,
        Step::OutOfRange,
        Step::WalkAway,
        Step::StaleQuote,
        Step::PackedFunds,
        Step::BankFunds,
        Step::Wandering,
        Step::TalkingStopsWander,
    ] {
        let fixture_outcome = character_prep::from_npc_fixture(
            clients,
            &mut fixture,
            step.npc(),
            // Up to six talk windows run one after another on a busy node.
            Duration::from_secs(if matches!(step, Step::TalkRate) {
                60
            } else {
                32
            }),
            async |mut client| {
                let result = async {
                    let definition = metadata
                        .npcs
                        .npcs
                        .iter()
                        .find(|entry| entry.key == step.npc())
                        .ok_or("NPC missing from bundle")?;
                    let actor = client_row_e02::approach(&mut client, world, definition).await?;
                    match step {
                        Step::Wandering | Step::TalkingStopsWander => {
                            let profile = walks
                                .profile(&definition.key)
                                .ok_or("Sam has no wandering profile")?;
                            check_wandering(step, &mut client, world, definition, actor, profile)
                                .await
                        }
                        _ => check(step, &mut client, world, definition, actor, &book).await,
                    }
                }
                .await;
                let logout = harness_support::seed_logout(&mut client).await;
                match (result, logout) {
                    (Ok(()), cleanup) => cleanup,
                    (Err(error), Ok(())) => Err(error),
                    (Err(error), Err(logout)) => Err(format!("{error}; logout:{logout}").into()),
                }
            },
        )
        .await;
        match fixture_outcome {
            Ok(()) => passes.push(step.name()),
            Err(error) => failures.push(format!("{}:{error}", step.name())),
        }
    }
    if failures.is_empty() {
        Ok(passes.join(","))
    } else {
        Err(format!("passed={} failed={}", passes.join(","), failures.join(";")).into())
    }
}

pub(super) async fn send_talk(
    client: &mut DevClientSession,
    actor: EntityRef,
    text: &str,
    expected: Disposition,
) -> TestResult<u64> {
    let payload = npc::encode_npc_talk_intent(&npc::NpcTalkIntent {
        npc_actor: actor,
        text: text.into(),
    })
    .map_err(|error| format!("encode talk: {error:?}"))?;
    let mut limited = 0;
    loop {
        let reply = character_prep::command_unless_busy(
            client,
            npc::CAPABILITY_NPC_SERVICE_V1,
            npc::COMMAND_TYPE_NPC_TALK_INTENT,
            &payload,
        )
        .await?;
        let observed = npc::decode_npc_intent_result(&reply.payload);
        if observed == Ok(expected) {
            return Ok(reply.server_sequence);
        }
        // Talks resent on a busy node fill the one-second window too; the player speaks again.
        if observed == Ok(Disposition::RateLimited) && limited < 3 {
            limited += 1;
            client
                .service_liveness(Duration::from_millis(1_100))
                .await?;
            continue;
        }
        return Err(format!(
            "{text:?}: expected {expected:?}, got {observed:?} ({:?})",
            reply.status
        )
        .into());
    }
}

async fn confirm_withdrawal(client: &mut DevClientSession, actor: EntityRef) -> TestResult<u64> {
    let payload = npc::encode_npc_talk_intent(&npc::NpcTalkIntent {
        npc_actor: actor,
        text: "yes".into(),
    })
    .map_err(|error| format!("encode confirmation: {error:?}"))?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let mut repeats = 0;
    loop {
        // The typed reply can hide a refusal detail.
        let (reply, frame) = client
            .session_mut()
            .gated_command_with_frame(
                npc::CAPABILITY_NPC_SERVICE_V1,
                npc::COMMAND_TYPE_NPC_TALK_INTENT,
                &payload,
            )
            .await?;
        let (_, raw) =
            oteryn_dev_client::native_session::GatedCommandResult::decode_wire_frame(&frame)?;
        if character_prep::is_busy_refusal(raw.status, &raw.payload)
            || (raw.status == oteryn_protocol_oteryn::CommandStatus::Rejected
                && raw.payload.is_empty())
        {
            let pause = Duration::from_millis(250);
            if tokio::time::Instant::now() + pause >= deadline {
                return Err("bank confirmation still busy".into());
            }
            client.service_liveness(pause).await?;
            if tokio::time::Instant::now() >= deadline {
                return Err("bank confirmation still busy".into());
            }
            repeats += 1;
            evidence(&format!(
                "A05_BANK command={} busy resend={repeats}",
                reply.command_id
            ));
            continue;
        }
        let observed = npc::decode_npc_intent_result(&reply.payload);
        if observed != Ok(Disposition::Ok) {
            return Err(format!(
                "bank confirmation: expected Ok, got {observed:?} ({:?})",
                reply.status
            )
            .into());
        }
        return Ok(reply.server_sequence);
    }
}

pub(super) async fn assert_silent(client: &mut DevClientSession, after: u64) -> TestResult {
    // A resources reply on the same connection is a barrier for the refusal's deltas.
    npc_sweep::balances(client).await?;
    if client.take_events().into_iter().any(|event| match event {
        SessionEvent::NpcConversation(delta) => delta.server_sequence > after,
        SessionEvent::NpcTradeWindow(delta) => delta.server_sequence > after,
        _ => false,
    }) {
        return Err("the refused talk changed the visible NPC conversation or shop".into());
    }
    Ok(())
}

pub(super) async fn conversation_after(
    client: &mut DevClientSession,
    sequence: u64,
) -> TestResult<npc::NpcConversation> {
    character_prep::await_state(client, "NPC conversation", |_, events| {
        events.into_iter().find_map(|event| match event {
            SessionEvent::NpcConversation(delta) if delta.server_sequence > sequence => {
                Some(delta.value)
            }
            _ => None,
        })
    })
    .await
}

pub(super) async fn greet(client: &mut DevClientSession, actor: EntityRef) -> TestResult {
    let sequence = send_talk(client, actor, "hi", Disposition::Ok).await?;
    if conversation_after(client, sequence).await?.open
        != Some((actor, npc::NpcConversationState::Open))
    {
        return Err("greeting did not open the conversation".into());
    }
    Ok(())
}

pub(super) async fn window_after(
    client: &mut DevClientSession,
    sequence: u64,
) -> TestResult<npc::NpcTradeWindow> {
    window_and_tail(client, sequence, &mut Vec::new()).await
}

async fn window_and_tail(
    client: &mut DevClientSession,
    sequence: u64,
    tail: &mut Vec<SessionEvent>,
) -> TestResult<npc::NpcTradeWindow> {
    character_prep::await_state(client, "NPC shop window", |_, events| {
        let mut events = events.into_iter();
        while let Some(event) = events.next() {
            if let SessionEvent::NpcTradeWindow(delta) = event
                && delta.server_sequence > sequence
            {
                // A follow tick can close the shop in the same batch.
                tail.extend(events);
                return Some(delta.value);
            }
        }
        None
    })
    .await
}

pub(super) async fn open_shop(
    client: &mut DevClientSession,
    actor: EntityRef,
) -> TestResult<npc::NpcTradeWindow> {
    open_shop_recording(client, actor, &mut Vec::new()).await
}

async fn open_shop_recording(
    client: &mut DevClientSession,
    actor: EntityRef,
    tail: &mut Vec<SessionEvent>,
) -> TestResult<npc::NpcTradeWindow> {
    greet(client, actor).await?;
    let sequence = send_talk(client, actor, "trade", Disposition::Ok).await?;
    let window = window_and_tail(client, sequence, tail).await?;
    if window.open.is_none_or(|(owner, _)| owner != actor) || window.offers.is_empty() {
        return Err("trade did not open the NPC's offers".into());
    }
    Ok(window)
}

fn npc_position(client: &DevClientSession, actor: EntityRef) -> TestResult<TilePos> {
    let entity = client
        .world_entities()
        .and_then(|entities| entities.iter().find(|entry| entry.entity == actor))
        .ok_or("NPC no longer visible")?;
    tile(entity.position)
}

/// Stand close to the wandering NPC, so its next step does not end the talk range.
async fn walk_beside(
    client: &mut DevClientSession,
    world: &BundleWorld,
    actor: EntityRef,
) -> TestResult {
    let mut last = String::new();
    for _ in 0..5 {
        let here = tile(client.world_spatial().actor_position)?;
        let at = npc_position(client, actor)?;
        let near = |cell: TilePos| {
            cell != at
                && cell.floor == at.floor
                && at.x.abs_diff(cell.x).max(at.y.abs_diff(cell.y)) <= 2
        };
        if near(here) {
            return Ok(());
        }
        let taken = visible_blocking_tiles(client);
        let path = route_avoiding(world, here, near, |cell| !taken.contains(&cell))
            .ok_or("no walkable tile beside the NPC")?;
        if let Err(error) = walk(client, world, &path).await {
            last = error.to_string();
        }
    }
    Err(format!("the walk did not end beside the NPC: {last}").into())
}

async fn walk_out(
    client: &mut DevClientSession,
    world: &BundleWorld,
    actor: EntityRef,
    observe: impl FnMut(&SessionEvent),
) -> TestResult {
    let here = tile(client.world_spatial().actor_position)?;
    let at = npc_position(client, actor)?;
    let path = route(world, here, |cell| {
        cell.floor == at.floor
            && u32::from(at.x.abs_diff(cell.x).max(at.y.abs_diff(cell.y)))
                == npc::TALK_RANGE_TILES + 2
    })
    .ok_or("no walkable tile two steps outside talk range")?;
    walk_with_landing_budget(
        client,
        &path,
        |at, direction| destination(world, at, direction),
        None,
        None,
        None,
        observe,
    )
    .await?;
    let here = tile(client.world_spatial().actor_position)?;
    let at = npc_position(client, actor)?;
    if here.floor != at.floor
        || u32::from(at.x.abs_diff(here.x).max(at.y.abs_diff(here.y))) <= npc::TALK_RANGE_TILES
    {
        return Err("walk did not end outside the live NPC's talk range".into());
    }
    Ok(())
}

async fn check(
    step: Step,
    client: &mut DevClientSession,
    world: &BundleWorld,
    definition: &oteryn_world_bundle::npc::Npc,
    actor: EntityRef,
    book: &crate::gameplay_transport::NpcTalkBook,
) -> TestResult {
    walk_beside(client, world, actor).await?;
    match step {
        Step::Wandering | Step::TalkingStopsWander => {
            return Err("walking step routed as dialogue".into());
        }
        Step::TopicWithoutGreeting => {
            let sequence = send_talk(client, actor, "trade", Disposition::NoConversation).await?;
            assert_silent(client, sequence).await?;
        }
        Step::UnknownTopic => {
            greet(client, actor).await?;
            let sequence = send_talk(client, actor, "xyzzy", Disposition::Ok).await?;
            let balance = send_talk(client, actor, "balance", Disposition::Ok).await?;
            let reply = character_prep::await_state(
                client,
                "first reply after unsupported topic",
                |_, events| {
                    events.into_iter().find_map(|event| match event {
                        SessionEvent::NpcConversation(delta)
                            if delta.server_sequence > sequence =>
                        {
                            Some((delta.server_sequence, delta.value))
                        }
                        _ => None,
                    })
                },
            )
            .await?;
            // The balance is a protocol barrier and requires the original focus.
            if reply.0 <= balance
                || reply.1.open != Some((actor, npc::NpcConversationState::Open))
                || !reply
                    .1
                    .lines
                    .iter()
                    .any(|line| line.starts_with("Your account balance is "))
            {
                return Err(
                    format!("unexpected conversation after unsupported topic: {reply:?}").into(),
                );
            }
        }
        Step::StaleActor => {
            greet(client, actor).await?;
            let stale = EntityRef {
                generation: actor
                    .generation
                    .checked_add(1)
                    .ok_or("generation overflow")?,
                ..actor
            };
            let sequence = send_talk(client, stale, "trade", Disposition::Stale).await?;
            if conversation_after(client, sequence).await? != npc::NpcConversation::default() {
                return Err("stale generation did not close the conversation".into());
            }
        }
        Step::TalkRate => {
            // Only talks inside one server second count. A window that latency stretched beyond it
            // proves nothing, so it is repeated from the start.
            let mut windows = 0;
            let limited = loop {
                windows += 1;
                walk_beside(client, world, actor).await?;
                let started = tokio::time::Instant::now();
                greet(client, actor).await?;
                // Four distinct talk intents fit in the owner's one-second window, including hi.
                for ordinal in 1..npc::MAX_TALK_INTENTS_PER_SECOND {
                    send_talk(client, actor, &format!("xyzzy{ordinal}"), Disposition::Ok).await?;
                }
                let limited = send_talk(client, actor, "name", Disposition::RateLimited).await;
                if limited.is_ok() || started.elapsed() < Duration::from_secs(1) || windows == 6 {
                    break limited;
                }
                evidence(&format!(
                    "A05_TALK_WINDOW attempt={windows} stretched_ms={}",
                    started.elapsed().as_millis()
                ));
                // The next window greets again, so this conversation has to end first.
                let sequence = send_talk(client, actor, "bye", Disposition::Ok).await?;
                if conversation_after(client, sequence).await?.open.is_some() {
                    return Err(
                        "farewell between talk windows did not close the conversation".into(),
                    );
                }
                client
                    .service_liveness(Duration::from_millis(1_100))
                    .await?;
            };
            assert_silent(client, limited?).await?;
        }
        Step::OutOfRange => {
            walk_out(client, world, actor, |_| {}).await?;
            let sequence = send_talk(client, actor, "hi", Disposition::NotInRange).await?;
            assert_silent(client, sequence).await?;
        }
        Step::WalkAway => {
            let mut during_walk = Vec::new();
            open_shop_recording(client, actor, &mut during_walk).await?;
            walk_out(client, world, actor, |event| {
                if matches!(
                    event,
                    SessionEvent::NpcConversation(_) | SessionEvent::NpcTradeWindow(_)
                ) {
                    during_walk.push(event.clone());
                }
            })
            .await?;
            let entry = book.get(&definition.key).ok_or("missing NPC dialogue")?;
            let expected = entry.walkaway();
            // Sam's authored walk-away line is unpersonalized (or empty for a silent goodbye).
            if expected.contains("|PLAYERNAME|") {
                return Err("Sam's walk-away line now requires a player name".into());
            }
            let mut conversation = false;
            let mut shop_closed = false;
            character_prep::await_state(
                client,
                "walk-away dialogue and closed shop",
                |_, events| {
                    for event in during_walk.drain(..).chain(events) {
                        match event {
                            SessionEvent::NpcConversation(delta) if delta.value.open.is_none() => {
                                conversation |= if expected.is_empty() {
                                    delta.value.lines.is_empty()
                                } else {
                                    delta.value.lines.as_slice() == [expected]
                                };
                            }
                            SessionEvent::NpcTradeWindow(delta) => {
                                shop_closed |=
                                    delta.value.open.is_none() && delta.value.offers.is_empty();
                            }
                            _ => {}
                        }
                    }
                    (conversation && shop_closed).then_some(())
                },
            )
            .await?;
        }
        Step::StaleQuote => {
            let shown = open_shop(client, actor).await?;
            let (_, revision) = shown.open.ok_or("shop revision missing")?;
            let (index, offer) = shown
                .offers
                .iter()
                .enumerate()
                .find(|(_, offer)| offer.side == npc::NpcTradeSide::Buy)
                .ok_or("Sam has no buy quote")?;
            let payload = npc::encode_npc_trade_intent(&npc::NpcTradeIntent {
                npc_actor: actor,
                catalogue_revision: revision,
                offer_index: u32::try_from(index)?,
                quantity: 1,
                side: offer.side,
                expected_unit_price: offer.unit_price.checked_add(1).ok_or("price overflow")?,
            })
            .map_err(|error| format!("stale quote encode: {error:?}"))?;
            let reply = character_prep::command_unless_busy(
                client,
                npc::CAPABILITY_NPC_SERVICE_V1,
                npc::COMMAND_TYPE_NPC_TRADE_INTENT,
                &payload,
            )
            .await?;
            if npc::decode_npc_intent_result(&reply.payload) != Ok(Disposition::Stale) {
                return Err(format!("stale price was not refused: {:?}", reply.payload).into());
            }
            if window_after(client, reply.server_sequence).await? != shown {
                return Err("stale price did not refresh the original quotes".into());
            }
        }
        Step::PackedFunds => {
            use oteryn_protocol_oteryn::trade_details::NPC_SHOPPING_BAG_PRICE;
            let balances = npc_sweep::balances(client).await?;
            let inventory = client
                .inventory()
                .ok_or("no backpack snapshot")?
                .entries
                .clone();
            let shown = open_shop(client, actor).await?;
            let (_, revision) = shown.open.ok_or("shop revision missing")?;
            let available = balances.bank_gold.saturating_add(balances.carried_gold);
            // An accepted packed amount may still cost more than the combined bank and purse.
            // Price includes the server rule's fee for every shopping bag.
            let (index, offer, quantity) = shown
                .offers
                .iter()
                .zip(&shown.details)
                .enumerate()
                .find_map(|(index, (offer, detail))| {
                    let packed = detail.packed?;
                    let price = u64::from(offer.unit_price);
                    let amount = (available / price.max(1))
                        .saturating_add(1)
                        .min(u64::from(packed.maximum_quantity));
                    let bags = packed.bags(amount * u64::from(offer.count));
                    (amount > 0 && amount * price + bags * NPC_SHOPPING_BAG_PRICE > available)
                        .then_some((index, offer, amount))
                })
                .ok_or("no packed offer exceeds the available balance")?;
            let payload = npc::encode_npc_trade_intent_for(
                &npc::NpcTradeIntent {
                    npc_actor: actor,
                    catalogue_revision: revision,
                    offer_index: u32::try_from(index)?,
                    quantity: u32::try_from(quantity)?,
                    side: offer.side,
                    expected_unit_price: offer.unit_price,
                },
                true,
            )
            .map_err(|error| format!("packed trade encode: {error:?}"))?;
            // RateLimited changes nothing and asks the player to send the same purchase later.
            let mut attempts = 0;
            let reply = loop {
                attempts += 1;
                let reply = character_prep::command_unless_busy(
                    client,
                    npc::CAPABILITY_NPC_SERVICE_V1,
                    npc::COMMAND_TYPE_NPC_TRADE_INTENT,
                    &payload,
                )
                .await?;
                if attempts == 4
                    || npc::decode_npc_intent_result(&reply.payload) != Ok(Disposition::RateLimited)
                {
                    break reply;
                }
                client
                    .service_liveness(Duration::from_millis(1_100))
                    .await?;
            };
            if npc::decode_npc_intent_result(&reply.payload) != Ok(Disposition::InsufficientFunds) {
                return Err(
                    format!("unaffordable packed purchase reply: {:?}", reply.payload).into(),
                );
            }
            let after = npc_sweep::balances(client).await?;
            if (after.bank_gold, after.carried_gold) != (balances.bank_gold, balances.carried_gold)
                || client
                    .inventory()
                    .ok_or("no backpack after refusal")?
                    .entries
                    != inventory
            {
                return Err("unaffordable packed purchase changed balance or backpack".into());
            }
        }
        Step::BankFunds => {
            greet(client, actor).await?;
            let before = npc_sweep::balances(client).await?;
            let amount = before
                .bank_gold
                .checked_add(1)
                .ok_or("bank amount overflow")?;
            let sequence = send_talk(
                client,
                actor,
                &format!("withdraw {amount} gold"),
                Disposition::Ok,
            )
            .await?;
            let prompt = conversation_after(client, sequence).await?;
            if prompt.lines != [format!("Do you want to withdraw {amount} gold?")] {
                return Err(format!("unexpected withdrawal prompt: {:?}", prompt.lines).into());
            }
            let sequence = confirm_withdrawal(client, actor).await?;
            let reply = conversation_after(client, sequence).await?;
            // npc_command.rs uses the same insufficient-balance line for a refused withdrawal.
            if reply.lines != ["There is not enough gold on your account."] {
                return Err(format!(
                    "withdrawal did not report insufficient bank funds: {:?}",
                    reply.lines
                )
                .into());
            }
            let after = npc_sweep::balances(client).await?;
            if (after.bank_gold, after.carried_gold) != (before.bank_gold, before.carried_gold) {
                return Err("refused withdrawal changed bank or purse".into());
            }
        }
    }
    Ok(())
}

async fn check_wandering(
    step: Step,
    client: &mut DevClientSession,
    world: &BundleWorld,
    definition: &oteryn_world_bundle::npc::Npc,
    actor: EntityRef,
    profile: oteryn_gameplay_npc::npc_actor::WalkProfile,
) -> TestResult {
    let before = npc_position(client, actor)?;
    client.take_events();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    let moved = loop {
        if tokio::time::Instant::now() >= deadline {
            return Err("Sam never stepped while unengaged".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        let at = npc_position(client, actor)?;
        if at != before {
            break at;
        }
    };
    if matches!(step, Step::Wandering) {
        let cardinal_step = moved.floor == before.floor
            && u32::from(moved.x.abs_diff(before.x)) + u32::from(moved.y.abs_diff(before.y)) == 1;
        let inside_radius = definition.placements.iter().any(|home| {
            moved.floor == home.floor
                && moved.x.abs_diff(home.x).max(moved.y.abs_diff(home.y)) <= profile.radius_tiles
        });
        if !cardinal_step || !inside_radius || !world.enterable(moved) {
            return Err(format!(
                "illegal Sam walk: {before:?} -> {moved:?}, radius={}",
                profile.radius_tiles
            )
            .into());
        }
        return Ok(());
    }
    if npc_lookup::live_npc(client, world, definition).await? != actor {
        return Err("Sam changed generations before the greeting".into());
    }
    greet(client, actor).await?;
    let focused_at = npc_position(client, actor)?;
    // Check across two full authored wander intervals, using the live entity stream.
    let deadline = tokio::time::Instant::now()
        + Duration::from_millis(profile.interval_ms.saturating_mul(2).saturating_add(1_000));
    while tokio::time::Instant::now() < deadline {
        client.service_liveness(Duration::from_millis(50)).await?;
        for event in client.take_events() {
            if let SessionEvent::WorldSpatialEntities(delta) = event
                && delta.value.update.iter().any(|entry| {
                    entry.entity == actor && tile(entry.position).ok() != Some(focused_at)
                })
            {
                return Err("Sam moved while the conversation was open".into());
            }
        }
        if npc_position(client, actor)? != focused_at {
            return Err("Sam left the focused tile".into());
        }
    }
    let sequence = send_talk(client, actor, "bye", Disposition::Ok).await?;
    if conversation_after(client, sequence).await?.open.is_some() {
        return Err("Sam's farewell did not close the conversation".into());
    }
    Ok(())
}
