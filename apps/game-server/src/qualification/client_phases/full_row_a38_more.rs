//! A38 behind the forcefield: the village, the fights, the ferry to Targuna and the seagull.
use super::*;
use oteryn_dev_client::{ChatDisposition, EntityKind};
use oteryn_protocol_oteryn::{
    depot::{DepotAction, DepotIntent, DepotOutcome, DepotReply},
    item_view::{EquipmentSlot, ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome},
    npc_service::{self as npc, NpcIntentDisposition, NpcTradeSide},
    world_map::MapOrigin,
    world_object::UseDisposition,
};
use seen::Cue;

const FOOTMAN: &str = "oteryn:creature.muglex_clan_footman";
/// The Newhaven monster that the one death needs; no island creature kills reliably.
const DEMON: &str = "oteryn:creature.demon";
/// newhaven/on_use_newhaven.lua:5-16: the ferry doors and the tile behind them.
const FERRY_DOOR: TilePos = pos(32556, 32497);
const FERRY_OUTSIDE: TilePos = pos(32557, 32497);
const FERRY_INSIDE: TilePos = pos(32555, 32497);
/// content/npcs/newhaven-routes.json, npc/anna.lua:64 and npc/a_seagull.lua:63.
const TARGUNA: TilePos = pos(31938, 31928);
const ROOKGAARD: TilePos = pos(32097, 32219);
const NEWHAVEN_TOWN: u32 = 33;
const TARGUNA_TOWN: u32 = 34;
/// CONST_ME_TELEPORT.
const TELEPORT: u32 = 11;
const GOLD: u32 = 3031;
const FISH: u32 = 3578;
const POTION: u32 = 266;
const HELMET: u32 = 3355;

/// The village and everything after it, in the order of a player.
pub(super) async fn island(steps: &mut Steps, game: &mut Game<'_>, vocation: &Vocation) {
    hunting_hint(steps, game, vocation).await;
    villagers(steps, game).await;
    Box::pin(fights(steps, game, vocation)).await;
    Box::pin(errands(steps, game)).await;
    Box::pin(too_young(steps, game)).await;
    Box::pin(death(steps, game, true)).await;
    if Box::pin(level_eight(steps, game)).await {
        Box::pin(ferry(steps, game)).await;
    } else {
        steps.blocked(
            &["ferry-door", "ferry-offer", "ferry-departure", "mainland"],
            "level-eight",
        );
    }
}

/// movement_update_tutorial_hunting.lua: the first step on either tile, and never again.
async fn hunting_hint(steps: &mut Steps, game: &mut Game<'_>, vocation: &Vocation) {
    steps
        .check("hunting-hint", 120, async {
            game.fresh();
            game.walk_to(|at| at == pos(32561, 32486), |at| !HUNTING.contains(&at))
                .await?;
            require(
                game.log.notices.is_empty(),
                ("no notice expected before the village gate, saw", &game.log),
            )?;
            game.cross(StepDirection::North, HUNTING[0]).await?;
            require(
                game.log.hints() == [vocation.hint] && game.log.shown() == [vocation.hint_text],
                (
                    "expected",
                    vocation.hint,
                    vocation.hint_text,
                    "saw",
                    &game.log,
                ),
            )
        })
        .await;
    steps
        .check("hunting-hint-once", 30, async {
            game.walk_to(|at| at == pos(32561, 32486), |_| true).await?;
            game.fresh();
            game.cross(StepDirection::North, HUNTING[0]).await?;
            require(
                game.log.notices.is_empty(),
                ("no second hunting hint expected, saw", &game.log),
            )
        })
        .await;
}

async fn player_name(clients: &SeamClients<'_>) -> TestResult<String> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_scalar(
        "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_one(&mut db)
    .await?)
}

async fn villagers(steps: &mut Steps, game: &mut Game<'_>) {
    // npc/gustavo_the_guard.lua:130
    steps
        .check(
            "guard",
            90,
            game.greeting(
                "oteryn:npc.gustavo_the_guard",
                "Those bloody goblins are too close to the village for my liking.",
            ),
        )
        .await;
    // npc/viola.lua:80
    steps
        .check("spell-teacher", 90, async {
            let name = player_name(game.clients).await?;
            game.greeting(
                "oteryn:npc.viola",
                &format!(
                    "Welcome {name}! Are you here to learn new wisdom or do you have time for a \
                     mission?"
                ),
            )
            .await
        })
        .await;
}

/// Walk to a footman and return the one beside the player.
async fn footman(game: &mut Game<'_>) -> TestResult<oteryn_dev_client::WorldSpatialEntity> {
    travel_to_spawn(&mut game.client, game.map.world, &game.map.spawns, FOOTMAN).await?;
    let name = creature_sweep::display_name(FOOTMAN)?;
    let at = game.client.world_spatial().actor_position;
    game.client
        .world_entities()
        .and_then(|view| {
            view.iter().find(|entry| {
                creature_sweep::creature_named(entry, name)
                    && entry.position.floor == at.floor
                    && entry
                        .position
                        .x
                        .abs_diff(at.x)
                        .max(entry.position.y.abs_diff(at.y))
                        <= 1
            })
        })
        .copied()
        .ok_or_else(|| format!("no {name} beside the player at {at:?}").into())
}

async fn fights(steps: &mut Steps, game: &mut Game<'_>, vocation: &Vocation) {
    steps
        .check("first-spell", 200, first_spell(game, vocation.spell))
        .await;
    // monster/…/muglex_clan_footman.lua:5 gives 25 experience. The low-level bonus is 100% up to
    // level 2 (crates/gameplay/characters/src/hunting_experience.rs:8-13); stamina adds at most
    // half of that again.
    steps
        .check("first-fight", 300, async {
            let before = game.stats().await?.0;
            let target = footman(game).await?;
            let kill = full_row_p05::hunt_target(&mut game.client, FOOTMAN, target).await?;
            let after = game.stats().await?.0;
            let gained = after.experience.checked_sub(before.experience);
            require(
                gained == Some(kill.gained_xp)
                    && (kill.raw_xp * 2..=kill.raw_xp * 3).contains(&kill.gained_xp),
                (
                    "expected 2 to 3 times the raw experience, saw",
                    kill.raw_xp,
                    kill.gained_xp,
                    gained,
                ),
            )?;
            require(
                kill.raw_xp == 25,
                ("footman expected 25 raw experience, saw", kill.raw_xp),
            )
        })
        .await;
    // The footman always carries gold (1 to 6) and a fish (1 or 2).
    steps.check("loot-gold", 300, loot(game, GOLD, 6)).await;
    steps.check("loot-fish", 300, loot(game, FISH, 2)).await;
    steps
        .check("level-two", 600, async {
            for _ in 0..5 {
                if game.stats().await?.0.level >= 2 {
                    break;
                }
                footman(game).await?;
                client_hunt::hunt(&mut game.client).await?;
            }
            let stats = game.stats().await?.0;
            game.watch(SETTLE).await?;
            let vitals = game.vitals()?;
            let gained = stats.level.saturating_sub(1);
            // 5 health and 5 mana for each level below 8; level 2 needs 100 experience.
            require(
                stats.level >= 2
                    && stats.experience >= 100
                    && vitals.max_health == 150 + 5 * gained
                    && vitals.max_mana == 55 + 5 * gained,
                (
                    "expected level 2 from fights with 155/60, saw",
                    stats,
                    vitals,
                ),
            )
        })
        .await;
    steps
        .check(
            "back-to-the-village",
            200,
            full_row_s15b::retreat_to_protection_zone(&mut game.client, game.map.world),
        )
        .await;
}

/// The words, the mana, the effect, the missile and the sound of the first attack spell.
async fn first_spell(game: &mut Game<'_>, spell: Spell) -> TestResult {
    let target = footman(game).await?;
    if spell.aimed {
        let attack = game
            .client
            .session_mut()
            .attack_target(Some(&target.entity))
            .await?;
        require(
            attack.status == CommandStatus::Accepted,
            ("attack before", spell.words, attack),
        )?;
    }
    game.fresh();
    let before = game.vitals()?.mana;
    let said = game
        .client
        .chat(&oteryn_dev_client::ChatIntent::Say {
            mode: oteryn_dev_client::ChatSpeechMode::Say,
            text: spell.words.into(),
        })
        .await?;
    let mut lowest = before;
    let until = tokio::time::Instant::now() + SETTLE;
    while tokio::time::Instant::now() < until {
        game.watch(Duration::from_millis(50)).await?;
        lowest = lowest.min(game.vitals()?.mana);
    }
    let mut cues = vec![Cue::Text(spell.words.into()), Cue::Effect(spell.effect)];
    if spell.missile != 0 {
        cues.push(Cue::Missile(spell.missile));
    }
    if spell.sound != 0 {
        cues.push(Cue::Sound(spell.sound));
    }
    let missing = game.log.seen.missing(&cues);
    require(
        said.status == CommandStatus::Accepted
            && said.disposition == ChatDisposition::Ok
            && lowest.checked_add(spell.mana) == Some(before)
            && missing.is_empty(),
        (
            "spell",
            spell.words,
            "expected mana cost",
            spell.mana,
            "from",
            before,
            "lowest",
            lowest,
            "missing",
            missing,
            (said, &game.log.seen),
        ),
    )
}

/// Kill one footman and take one stack of `id` from its corpse.
async fn loot(game: &mut Game<'_>, id: u32, most: u64) -> TestResult {
    let key = reference(id)?;
    footman(game).await?;
    let before = full_row_c02::count(&game.client, key)?;
    client_hunt::hunt_with_loot(&mut game.client, Some(key)).await?;
    let after = full_row_c02::count(&game.client, key)?;
    require(
        after > before && after - before <= most,
        (
            "item",
            id,
            "expected 1 to",
            most,
            "more, saw",
            before,
            after,
        ),
    )
}

/// Food, equipment, the shop and the bank.
async fn errands(steps: &mut Steps, game: &mut Game<'_>) {
    // data/scripts/actions/items/foods.lua:8, fish {12, "Munch."}.
    steps
        .check("food", 30, async {
            let fish = reference(FISH)?;
            let before = full_row_c02::count(&game.client, fish)?;
            let handle = game
                .client
                .inventory()
                .and_then(|view| {
                    view.entries
                        .iter()
                        .find(|item| item.item_definition_ref == fish)
                })
                .map(|item| item.handle)
                .ok_or("no fish to eat")?;
            game.fresh();
            let (_, used, _) = character_prep::use_item_unless_busy(
                &mut game.client,
                handle,
                Duration::from_secs(10),
            )
            .await?;
            game.watch(SETTLE).await?;
            let after = full_row_c02::count(&game.client, fish)?;
            require(
                used == UseDisposition::Committed && after + 1 == before && game.log.says("Munch."),
                (
                    "one fish and Munch. expected, saw",
                    used,
                    before,
                    after,
                    &game.log,
                ),
            )
        })
        .await;
    steps.check("equip", 40, wear_helmet_again(game)).await;
    Box::pin(shop(steps, game)).await;
    steps.check("island-bank", 90, island_bank(game)).await;
}

async fn wear_helmet_again(game: &mut Game<'_>) -> TestResult {
    let helmet = reference(HELMET)?;
    let source = game
        .client
        .inventory()
        .and_then(|view| {
            view.equipment
                .iter()
                .find(|worn| worn.slot == EquipmentSlot::Head)
        })
        .filter(|worn| worn.item.item_definition_ref == helmet)
        .map(|worn| worn.item.handle)
        .ok_or("the starter helmet is not worn")?;
    let (moved, payload, _) = character_prep::move_item_unless_busy(
        &mut game.client,
        &ItemMoveIntent {
            source,
            destination: ItemMoveDestination::MainBackpack,
        },
    )
    .await?;
    require(
        moved.outcome == ItemMoveOutcome::Moved,
        ("take off the helmet", moved, payload),
    )?;
    character_prep::await_state(
        &mut game.client,
        "the helmet in the backpack",
        |client, _| {
            client.inventory().filter(|view| {
                view.entries
                    .iter()
                    .any(|item| item.item_definition_ref == helmet)
                    && view
                        .equipment
                        .iter()
                        .all(|worn| worn.slot != EquipmentSlot::Head)
            })?;
            Some(())
        },
    )
    .await?;
    full_row_c02::equip(&mut game.client, helmet, EquipmentSlot::Head).await
}

/// Lines and window of one `trade`; both can come in the same frame.
async fn open_trade(
    game: &mut Game<'_>,
    actor: EntityRef,
) -> TestResult<(Vec<String>, npc::NpcTradeWindow)> {
    game.talk(actor, "hi").await?;
    game.watch(Duration::from_millis(300)).await?;
    let sequence =
        full_row_a05::send_talk(&mut game.client, actor, "trade", NpcIntentDisposition::Ok).await?;
    let mut lines = Vec::new();
    let window = character_prep::await_state(&mut game.client, "the shop window", |_, events| {
        let mut window = None;
        for event in events {
            match event {
                SessionEvent::NpcConversation(delta) if delta.server_sequence > sequence => {
                    lines.extend(delta.value.lines);
                }
                SessionEvent::NpcTradeWindow(delta) if delta.server_sequence > sequence => {
                    window = Some(delta.value);
                }
                _ => {}
            }
        }
        window
    })
    .await?;
    Ok((lines, window))
}

async fn shop(steps: &mut Steps, game: &mut Game<'_>) {
    const AFTER: &[&str] = &["shop-words", "shop-prices", "sell-loot", "buy-potion"];
    const KEY: &str = "oteryn:npc.avriel";
    // npc/avriel.lua:74
    steps
        .check("shop-greeting", 120, async {
            let name = player_name(game.clients).await?;
            game.greeting(
                KEY,
                &format!(
                    "Welcome to my little shop, {name}! Are you looking to trade anything precious?"
                ),
            )
            .await
        })
        .await;
    let Some((actor, lines, window)) = steps
        .check("shop-window", 60, async {
            let actor = game.visit(KEY).await?;
            let (lines, window) = open_trade(game, actor).await?;
            Ok((actor, lines, window))
        })
        .await
    else {
        steps.blocked(AFTER, "shop-window");
        return;
    };
    // npc/avriel.lua:77
    steps
        .check("shop-words", 1, async {
            require(
                lines
                    .iter()
                    .any(|line| line == "Of course, take a look and see what might interest you."),
                ("trade answer expected, heard", &lines),
            )
        })
        .await;
    // npc/avriel.lua, npcConfig.shop. `Buy` is what the player pays.
    steps
        .check("shop-prices", 5, async {
            let index = provisioning::item_index()?;
            let mut wrong = Vec::new();
            for (id, side, price) in [
                (POTION, NpcTradeSide::Buy, 50),
                (268, NpcTradeSide::Buy, 56),
                (FISH, NpcTradeSide::Buy, 5),
                (3723, NpcTradeSide::Buy, 6),
                (3003, NpcTradeSide::Buy, 50),
                (FISH, NpcTradeSide::Sell, 2),
                (3337, NpcTradeSide::Sell, 5),
                (3294, NpcTradeSide::Sell, 10),
                (3462, NpcTradeSide::Sell, 5),
                (3274, NpcTradeSide::Sell, 7),
                (3003, NpcTradeSide::Sell, 8),
                (3723, NpcTradeSide::Sell, 2),
                (285, NpcTradeSide::Sell, 5),
            ] {
                let key = provisioning::item_reference(&index, id)?;
                let shown: Vec<_> = window
                    .offers
                    .iter()
                    .filter(|offer| {
                        offer.item_definition_ref == key.get()
                            && offer.side == side
                            && offer.count == 1
                    })
                    .map(|offer| offer.unit_price)
                    .collect();
                if shown != [price] {
                    wrong.push(format!(
                        "item {id} {side:?} expected {price}, saw {shown:?}"
                    ));
                }
            }
            require(wrong.is_empty(), wrong)
        })
        .await;
    let mut window = window;
    // npc/avriel.lua:136
    steps
        .check("sell-loot", 30, async {
            game.fresh();
            trade(game, actor, &mut window, FISH, NpcTradeSide::Sell).await?;
            require(
                game.log.says("Sold 1x fish for 2 gold."),
                ("expected the sale text, saw", &game.log),
            )
        })
        .await;
    steps
        .check(
            "buy-potion",
            30,
            trade(game, actor, &mut window, POTION, NpcTradeSide::Buy),
        )
        .await;
    steps
        .check("shop-goodbye", 15, async {
            npc_lookup::say_goodbye(&mut game.client, actor)
                .await
                .map(drop)
        })
        .await;
}

/// Trade one piece at the shown price: exactly one item and its price change hands.
async fn trade(
    game: &mut Game<'_>,
    actor: EntityRef,
    window: &mut npc::NpcTradeWindow,
    id: u32,
    side: NpcTradeSide,
) -> TestResult {
    let key = reference(id)?;
    let gold = money(game).await?;
    let held = full_row_c02::count(&game.client, key)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let price = loop {
        let (_, revision) = window.open.ok_or("the shop window closed")?;
        let (index, offer) = window
            .offers
            .iter()
            .enumerate()
            .find(|(_, offer)| {
                offer.item_definition_ref == key.get() && offer.side == side && offer.count == 1
            })
            .ok_or_else(|| format!("no {side:?} offer for item {id}"))?;
        let price = offer.unit_price;
        let payload = npc::encode_npc_trade_intent(&npc::NpcTradeIntent {
            npc_actor: actor,
            catalogue_revision: revision,
            offer_index: u32::try_from(index)?,
            side,
            quantity: 1,
            expected_unit_price: price,
        })
        .map_err(|error| format!("trade encode: {error:?}"))?;
        let reply = character_prep::command_unless_busy(
            &mut game.client,
            npc::CAPABILITY_NPC_SERVICE_V1,
            npc::COMMAND_TYPE_NPC_TRADE_INTENT,
            &payload,
        )
        .await?;
        match npc::decode_npc_intent_result(&reply.payload) {
            Ok(NpcIntentDisposition::Ok) => break price,
            Ok(NpcIntentDisposition::RateLimited) if tokio::time::Instant::now() < deadline => {
                game.watch(Duration::from_millis(1_100)).await?;
            }
            // The server answers an outdated window with the current one.
            Ok(NpcIntentDisposition::Stale) if tokio::time::Instant::now() < deadline => {
                *window =
                    full_row_a05::window_after(&mut game.client, reply.server_sequence).await?;
            }
            other => return Err(format!("{side:?} one of item {id}: {other:?}").into()),
        }
    };
    game.watch(SETTLE).await?;
    let price = u64::from(price);
    let (items, money_left) = match side {
        NpcTradeSide::Buy => (held.checked_add(1), gold.checked_sub(price)),
        NpcTradeSide::Sell => (held.checked_sub(1), gold.checked_add(price)),
    };
    let now = (
        Some(full_row_c02::count(&game.client, key)?),
        Some(money(game).await?),
    );
    require(
        now == (items, money_left),
        ("item", id, side, "expected", items, money_left, "saw", now),
    )
}

/// Bank and backpack gold together.
async fn money(game: &mut Game<'_>) -> TestResult<u64> {
    let money = npc_sweep::balances(&mut game.client).await?;
    Ok(money.bank_gold + money.carried_gold)
}

/// BANK-0 §4.4 (Q1 b) as the bank owner applies it (durability/bank.rs:755-778, 2134): a
/// character that has not left the start island cannot deposit. Crystal's Flavius takes the
/// deposit (npc/flavius.lua:99); the decided rule wins here. Greeting: npc/flavius.lua:108.
async fn island_bank(game: &mut Game<'_>) -> TestResult {
    let actor = game.visit("oteryn:npc.flavius").await?;
    let before = npc_sweep::balances(&mut game.client).await?;
    let mut wrong = Vec::new();
    for (said, expected) in [
        (
            "hi",
            "Welcome to the Tibian bank, young adventurer! Deposit your gold or withdraw your \
             money from your bank account. Remember to deposit all of your gold before you leave \
             here. I can also explain the functions of your bank account to you.",
        ),
        ("balance", "Your account balance is 0 gold."),
    ] {
        if let Err(error) = game.dialogue(actor, &[(said, expected)]).await {
            wrong.push(error.to_string());
        }
    }
    // content/npcs/bank-dialogue.json, junior_account.
    const REFUSAL: &str = "You can use the bank once you have left the island.";
    let mut heard = game.talk(actor, "deposit 1 gold").await?;
    if !heard.iter().any(|line| line == REFUSAL) {
        heard.extend(game.talk(actor, "yes").await?);
    }
    if !heard.iter().any(|line| line == REFUSAL) {
        wrong.push(format!("deposit: expected {REFUSAL:?}, heard {heard:?}"));
    }
    let after = npc_sweep::balances(&mut game.client).await?;
    if (after.bank_gold, after.carried_gold) != (before.bank_gold, before.carried_gold) {
        wrong.push(format!(
            "deposit refused, yet gold moved from {}/{} to {}/{}",
            before.bank_gold, before.carried_gold, after.bank_gold, after.carried_gold
        ));
    }
    npc_lookup::say_goodbye(&mut game.client, actor).await?;
    require(wrong.is_empty(), wrong)
}

/// Use the sealed ferry door as it is drawn: 51777 or 51778 on the tile.
async fn use_ferry_door(game: &mut Game<'_>) -> TestResult<UseDisposition> {
    game.fresh();
    let (ordinal, revision) = game
        .client
        .session_mut()
        .world_map_snapshot()
        .and_then(|map| {
            map.tiles
                .iter()
                .find(|shown| tile(shown.position).ok() == Some(FERRY_DOOR))
                .and_then(|shown| {
                    shown.items.iter().find_map(|item| match item.origin {
                        MapOrigin::BaseOrdinal {
                            ordinal,
                            object_revision,
                        } if matches!(item.appearance_id, 51_777 | 51_778) => {
                            Some((ordinal, object_revision))
                        }
                        _ => None,
                    })
                })
        })
        .ok_or_else(|| format!("no ferry door is drawn at {FERRY_DOOR:?}"))?;
    let key = crate::map::view::placement_key(FERRY_DOOR, ordinal).ok_or("ferry door key")?;
    let mut placement = game.map.world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let used = game.client.use_object(&placement, revision).await?;
    game.watch(SETTLE).await?;
    Ok(used.disposition)
}

/// Below level 8 neither the door nor Anna lets the player leave.
async fn too_young(steps: &mut Steps, game: &mut Game<'_>) {
    // newhaven/on_use_newhaven.lua:6-9
    steps
        .check("young-at-the-door", 120, async {
            game.walk_to(|at| at == FERRY_OUTSIDE, |_| true).await?;
            let used = use_ferry_door(game).await?;
            game.require_at(FERRY_OUTSIDE)?;
            require(
                game.log.says("You need to be at least level 8."),
                ("expected the level text at the door, saw", used, &game.log),
            )
        })
        .await;
    character_prep::declare_seeded(
        ROW,
        "a place beside Anna",
        "her house opens at level 8 only; her own refusal is checked all the same",
    );
    if steps
        .check(
            "beside-anna",
            150,
            game.place(FERRY_INSIDE, "anna-under-level-8"),
        )
        .await
        .is_none()
    {
        steps.blocked(&["young-at-anna"], "beside-anna");
        return;
    }
    // npc/anna.lua:136, 83-85, 91-94
    steps
        .check("young-at-anna", 60, async {
            let actor = game.visit("oteryn:npc.anna").await?;
            let at = game.at()?;
            let heard = game
                .dialogue(
                    actor,
                    &[
                        (
                            "hi",
                            "Hello, my friend. Do you seek passage to the island Targuna?",
                        ),
                        (
                            "passage",
                            "You need to be at least level 8 to travel to Targuna. Keep training!",
                        ),
                        ("yes", "You need to be at least level 8 to travel."),
                    ],
                )
                .await;
            game.require_at(at)?;
            heard
        })
        .await;
    steps
        .check(
            "outside-again",
            150,
            game.place(FERRY_OUTSIDE, "back-from-anna"),
        )
        .await;
}

/// The temple of a town in the served world.
fn temple(game: &Game<'_>, town: u32) -> TestResult<TilePos> {
    game.map
        .world
        .base()
        .subareas
        .town(town)
        .and_then(|area| area.temple.as_ref())
        .map(|at| TilePos {
            x: at.x,
            y: at.y,
            floor: at.floor,
        })
        .ok_or_else(|| format!("town {town} has no temple").into())
}

/// One death. With a vocation: the temple of Newhaven; without: the islet
/// (newhaven/on_death_newhaven.lua:5-8, owner 2026-10-22 in TUTORIAL-1.md:234). Below level 8 no
/// experience is lost (player.cpp, Player::death) and no item up to level 8 (D65); health and mana
/// are full again (D63).
async fn death(steps: &mut Steps, game: &mut Game<'_>, vocation: bool) {
    const AFTER: &[&str] = &["death-words", "death-respawn", "death-keeps"];
    character_prep::declare_seeded(
        ROW,
        "a demon beside the player",
        "one certain death on the island in a bounded time",
    );
    let mut demon = None;
    let died = steps
        .check("death", 150, async {
            let before = game.kept().await?;
            game.fresh();
            let killer =
                full_row_p05::spawn_beside(&mut game.client, game.map.world, DEMON, ROW).await?;
            demon = Some(killer.entity);
            let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
            loop {
                game.client
                    .service_liveness(Duration::from_millis(100))
                    .await?;
                let events = game.client.take_events();
                game.log.note(&events);
                if events.iter().any(|event| {
                    matches!(event, SessionEvent::ActorVitals(delta)
                        if delta.value.health == 0 || delta.value.death_occurrence_id.is_some())
                }) {
                    break;
                }
                if tokio::time::Instant::now() >= deadline {
                    return Err(format!("the demon did not kill: {:?}", game.vitals()).into());
                }
            }
            game.watch(Duration::from_secs(3)).await?;
            Ok(before)
        })
        .await;
    if let Some(demon) = demon {
        steps
            .check("demon-removed", 15, async {
                let identity: String = demon
                    .identity
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect();
                let reply = request_fixture_control(
                    uuid_text(game.client.join_snapshot().game_session_id.as_bytes()),
                    "--dismiss",
                    format!("{identity} {}", demon.generation),
                )
                .await?;
                require(reply.trim() == "dismissed", ("dismiss the demon", reply))
            })
            .await;
    }
    let Some(before) = died else {
        steps.blocked(AFTER, "death");
        return;
    };
    // player.cpp:4125
    steps
        .check("death-words", 1, async {
            let cue = [Cue::TextAs("advance".into(), "You are dead.".into())];
            let missing = game.log.seen.missing(&cue);
            require(
                missing.is_empty(),
                ("missing", missing, "saw", &game.log.seen),
            )
        })
        .await;
    steps
        .check("death-respawn", 15, async {
            let expected = if vocation {
                temple(game, NEWHAVEN_TOWN)?
            } else {
                ISLET
            };
            game.require_at(expected)?;
            let vitals = game.vitals()?;
            require(
                (vitals.health, vitals.mana) == (vitals.max_health, vitals.max_mana),
                ("full health and mana expected after the death, saw", vitals),
            )
        })
        .await;
    steps
        .check("death-keeps", 15, async {
            let after = game.kept().await?;
            let expected = Kept {
                at: after.at,
                ..before
            };
            require(
                after == expected,
                ("no loss expected", expected, "saw", after),
            )
        })
        .await;
}

/// Level 8 needs 4200 experience, some eighty footmen. The levels after the earned ones are
/// seeded up to 4199; the last point comes from a real fight.
async fn level_eight(steps: &mut Steps, game: &mut Game<'_>) -> bool {
    let ready = steps
        .check("near-level-eight", 180, async {
            game.leave().await?;
            near_level_eight(game.clients).await?;
            game.enter().await?;
            let stats = game.stats().await?.0;
            require(
                (stats.level, stats.experience) == (7, 4_199),
                ("expected the seeded level 7 with 4199, saw", stats),
            )
        })
        .await;
    if ready.is_none() {
        steps.blocked(&["level-eight"], "near-level-eight");
        return false;
    }
    let reached = steps
        .check("level-eight", 400, async {
            for _ in 0..3 {
                if strike(game).await? {
                    break;
                }
            }
            let stats = game.stats().await?.0;
            require(
                stats.level == 8 && stats.experience >= 4_200,
                ("expected level 8 from the last kill, saw", stats),
            )
        })
        .await
        .is_some();
    if !reached {
        steps.blocked(&["level-eight-values"], "level-eight");
        return false;
    }
    // player.cpp:3695. 185 health and 90 mana for every vocation; capacity 470 oz and the 200 oz
    // of D1199.
    steps
        .check("level-eight-values", 5, async {
            let vitals = game.vitals()?;
            require(
                (vitals.max_health, vitals.max_mana) == (185, 90)
                    && game.log.says("You advanced from Level 7 to Level 8.")
                    && game.log.capacity.is_some_and(|(all, _)| all == 67_000),
                (
                    "expected 185/90, capacity 67000 and the level text, saw",
                    vitals,
                    &game.log,
                ),
            )
        })
        .await;
    true
}

/// Fight one footman and keep everything that is shown. `true` when the player advanced.
async fn strike(game: &mut Game<'_>) -> TestResult<bool> {
    let before = game.stats().await?.0.level;
    let target = footman(game).await?;
    game.fresh();
    let attack = game
        .client
        .session_mut()
        .attack_target(Some(&target.entity))
        .await?;
    require(
        attack.status == CommandStatus::Accepted,
        ("attack the footman", attack),
    )?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    loop {
        game.watch(Duration::from_millis(200)).await?;
        let live = game
            .client
            .world_entities()
            .and_then(|view| view.get(&target.entity))
            .filter(|entity| entity.kind == EntityKind::Creature)
            .map(|entity| entity.position);
        let Some(live) = live else { break };
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("the footman at {live:?} did not die in 90 s").into());
        }
        let goal = tile(live)?;
        if !within(game.at()?, goal, 1)
            && let Err(error) =
                full_row_a17::walk_beside(&mut game.client, game.map.world, goal).await
        {
            evidence(&format!("A38_CHASE goal={goal:?} {error}"));
        }
    }
    game.watch(SETTLE).await?;
    Ok(game.stats().await?.0.level > before)
}

/// One more experience receipt on the character's own chain, copied from its last real kill.
async fn near_level_eight(clients: &SeamClients<'_>) -> TestResult {
    character_prep::declare_seeded(
        ROW,
        "experience up to 4199",
        "level 8 needs about eighty footmen; the first levels were earned and the last is too",
    );
    let character = clients.characters[0].as_slice();
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = db.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let mut written = Vec::new();
    for statement in [
        "INSERT INTO game_character_xp_receipts
         SELECT (jsonb_populate_record(b, jsonb_build_object(
             'reward_occurrence_id', game_character_uuid_v7()::text,
             'original_character_revision', p.character_revision,
             'committed_character_revision', p.character_revision + 1,
             'level_before', p.level, 'level_after', 7,
             'experience_before', p.total_experience, 'experience_after', 4199,
             'experience_awarded', 4199 - p.total_experience,
             'committed_at', greatest(b.committed_at,
                 floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint)))).*
         FROM game_character_xp_receipts b
         JOIN game_character_progression_state p ON p.character_id=b.character_id
         WHERE b.character_id=encode($1,'hex')::uuid AND p.total_experience < 4199
         ORDER BY b.committed_character_revision DESC LIMIT 1",
        "UPDATE game_character_progression_state
         SET character_revision=character_revision+1, level=7, total_experience=4199
         WHERE character_id=encode($1,'hex')::uuid AND total_experience < 4199",
        "UPDATE game_character_roots SET character_revision=character_revision+1
         WHERE character_id=encode($1,'hex')::uuid",
    ] {
        written.push(
            sqlx::query(statement)
                .bind(character)
                .execute(&mut *tx)
                .await?
                .rows_affected(),
        );
    }
    if written != [1, 1, 1] {
        return Err(format!(
            "level seed wrote receipt, progression and root rows {written:?}; it needs one real kill"
        )
        .into());
    }
    // The server's own check, so a wrong seed fails here and not at the next login.
    sqlx::query("SELECT game_verify_training_integrity(encode($1,'hex')::uuid)")
        .bind(character)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

async fn ferry(steps: &mut Steps, game: &mut Game<'_>) {
    // newhaven/on_use_newhaven.lua:11-13
    let inside = steps
        .check("ferry-door", 200, async {
            game.walk_to(|at| at == FERRY_OUTSIDE, |_| true).await?;
            let used = use_ferry_door(game).await?;
            game.require_at(FERRY_INSIDE)?;
            let cue = [Cue::Effect(TELEPORT)];
            require(
                game.log.seen.missing(&cue).is_empty(),
                ("teleport effect expected, saw", used, &game.log.seen),
            )
        })
        .await;
    if inside.is_none() {
        character_prep::declare_seeded(
            ROW,
            "a place beside Anna",
            "the ferry door did not open at level 8; the crossing is checked all the same",
        );
        if steps
            .check("ferry-house", 150, game.place(FERRY_INSIDE, "ferry-house"))
            .await
            .is_none()
        {
            steps.blocked(
                &["ferry-offer", "ferry-departure", "mainland"],
                "ferry-house",
            );
            return;
        }
    }
    // npc/anna.lua:88 and :110-113
    steps
        .check("ferry-offer", 60, async {
            let actor = game.visit("oteryn:npc.anna").await?;
            game.talk(actor, "hi").await?;
            let heard = game
                .dialogue(
                    actor,
                    &[
                        (
                            "passage",
                            "I'm offering a ferry service to the island Targuna, are you interested?",
                        ),
                        (
                            "no",
                            "No problem. Come back when you're ready to explore Targuna!",
                        ),
                    ],
                )
                .await;
            npc_lookup::say_goodbye(&mut game.client, actor).await?;
            heard
        })
        .await;
    // npc/anna.lua:98-107
    let left = steps
        .check("ferry-departure", 60, async {
            let before = game.kept().await?;
            let actor = game.visit("oteryn:npc.anna").await?;
            game.talk(actor, "hi").await?;
            game.talk(actor, "passage").await?;
            depart(game, actor, "yes").await?;
            game.require_at(TARGUNA)?;
            let after = game.kept().await?;
            let expected = Kept {
                at: TARGUNA,
                ..before
            };
            require(after == expected, ("crossing expected", expected, after))
        })
        .await;
    if left.is_none() {
        steps.blocked(&["mainland"], "ferry-departure");
        return;
    }
    steps
        .check("ferry-words", 1, async {
            let cue = [Cue::EffectAt(actor_at(TARGUNA), TELEPORT)];
            require(
                game.log.says(
                    "Very well, I'll take you to Targuna then. The locals there could use a \
                     helping hand!",
                ) && game.log.seen.missing(&cue).is_empty(),
                ("departure line and effect 11 expected, saw", &game.log.seen),
            )
        })
        .await;
    Box::pin(mainland(steps, game)).await;
}

fn actor_at(at: TilePos) -> ActorPosition {
    ActorPosition {
        x: i32::from(at.x),
        y: i32::from(at.y),
        floor: -i16::from(at.floor),
    }
}

/// The last word of a passage. What it shows stays in the log.
async fn depart(game: &mut Game<'_>, actor: EntityRef, word: &str) -> TestResult {
    game.watch(Duration::from_millis(300)).await?;
    game.fresh();
    full_row_a05::send_talk(&mut game.client, actor, word, NpcIntentDisposition::Ok).await?;
    game.watch(Duration::from_secs(4)).await
}

async fn home_town(clients: &SeamClients<'_>) -> TestResult<(Option<i32>, Option<i16>)> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let character = clients.characters[0].as_slice();
    let town = sqlx::query_scalar(
        "SELECT town_id FROM game_character_home_towns WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character)
    .fetch_optional(&mut db)
    .await?;
    let step = sqlx::query_scalar(
        "SELECT step::smallint FROM game_character_tutorial
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character)
    .fetch_optional(&mut db)
    .await?;
    Ok((town, step))
}

async fn mainland(steps: &mut Steps, game: &mut Game<'_>) {
    // npc/anna.lua:103-107; tutorial step 3 is "departed" (TUTORIAL-1.md, step 7).
    steps
        .check("home-town", 15, async {
            let stored = home_town(game.clients).await?;
            let temple = temple(game, TARGUNA_TOWN)?;
            require(
                stored == (i32::try_from(TARGUNA_TOWN).ok(), Some(3)),
                (
                    "expected home town 34 and a finished tutorial, saw",
                    stored,
                    temple,
                ),
            )
        })
        .await;
    // Anna sails one way and Newhaven is an island: no way on foot leads back.
    steps
        .check("no-way-back", 60, async {
            let back =
                town_action_route(game.map.world, TARGUNA, |at| within(at, ARRIVAL, 30), true);
            require(
                back.is_none(),
                (
                    "no way back to Newhaven expected, saw",
                    back.map(|way| way.len()),
                ),
            )
        })
        .await;
    steps
        .check("relog-after-arrival", 120, async {
            game.relog().await?;
            game.require_at(TARGUNA)?;
            require(
                game.log.notices.is_empty(),
                (
                    "no tutorial notice expected on the mainland, saw",
                    &game.log,
                ),
            )
        })
        .await;
    // scripts/quests/targuna/movements_main_continent_hint.lua: the first step on the ring.
    steps
        .check("mainland-hint", 40, async {
            game.fresh();
            game.walk_to(|at| at == pos(31938, 31926), |_| true).await?;
            game.watch(SETTLE).await?;
            require(
                game.log.hints() == [13],
                ("expected hint 13 once, saw", &game.log),
            )?;
            game.walk_to(|at| at == pos(31938, 31927), |_| true).await?;
            game.fresh();
            game.walk_to(|at| at == pos(31938, 31926), |_| true).await?;
            game.watch(SETTLE).await?;
            require(
                game.log.notices.is_empty(),
                ("no second hint 13 expected, saw", &game.log),
            )
        })
        .await;
    steps.check("mainland-bank", 120, mainland_bank(game)).await;
    steps.check("depot", 200, depot(game)).await;
}

/// Adrian, the banker of Targuna: 1 gold in and out again. The words are those of Crystal
/// data/npclib/npc_system/bank_system.lua:94-198, the greeting npc/adrian.lua:111.
async fn mainland_bank(game: &mut Game<'_>) -> TestResult {
    let actor = game.visit("oteryn:npc.adrian").await?;
    let start = npc_sweep::balances(&mut game.client).await?;
    require(
        start.carried_gold >= 1,
        ("gold from the island expected, saw", start.carried_gold),
    )?;
    let mut wrong = Vec::new();
    for (lines, bank) in [
        (
            [
                ("deposit 1 gold", "Would you really like to deposit 1 gold?"),
                (
                    "yes",
                    "Alright, we have added the amount of 1 gold to your balance. You can \
                     withdraw your money anytime you want to.",
                ),
            ],
            start.bank_gold + 1,
        ),
        (
            [
                (
                    "withdraw 1 gold",
                    "Are you sure you wish to withdraw 1 gold from your bank account?",
                ),
                (
                    "yes",
                    "Here you are, 1 gold. Please let me know if there is something else I can \
                     do for you.",
                ),
            ],
            start.bank_gold,
        ),
    ] {
        if bank > start.bank_gold {
            game.talk(actor, "hi").await?;
        }
        if let Err(error) = game.dialogue(actor, &lines).await {
            wrong.push(error.to_string());
        }
        game.watch(SETTLE).await?;
        let now = npc_sweep::balances(&mut game.client).await?;
        let total = start.bank_gold + start.carried_gold;
        if now.bank_gold != bank || now.bank_gold + now.carried_gold != total {
            wrong.push(format!(
                "expected {bank} gold in the bank and {total} together, saw {} and {}",
                now.bank_gold, now.carried_gold
            ));
        }
    }
    npc_lookup::say_goodbye(&mut game.client, actor).await?;
    require(wrong.is_empty(), wrong)
}

async fn depot_box(
    game: &mut Game<'_>,
    town: Option<u16>,
    action: DepotAction,
) -> TestResult<DepotReply> {
    full_row_e08::depot_intent(
        &mut game.client,
        DepotIntent {
            town,
            box_number: 1,
            page: 0,
            action,
        },
    )
    .await
}

/// The rope goes into the depot and comes back.
async fn depot(game: &mut Game<'_>) -> TestResult {
    let rope = reference(3003)?;
    let world = game.map.world;
    game.walk_to(|at| near_locker(world, at), |_| true).await?;
    let held = full_row_c02::count(&game.client, rope)?;
    let opened = depot_box(game, None, DepotAction::Browse).await?;
    require(
        opened.outcome == DepotOutcome::Opened && opened.entries.is_empty(),
        ("an empty depot expected, saw", &opened),
    )?;
    let handle = game
        .client
        .inventory()
        .and_then(|view| {
            view.entries
                .iter()
                .find(|item| item.item_definition_ref == rope)
        })
        .map(|item| item.handle)
        .ok_or("the starter rope is gone")?;
    let stored = depot_box(game, opened.town, DepotAction::Deposit(handle)).await?;
    game.watch(SETTLE).await?;
    let left = full_row_c02::count(&game.client, rope)?;
    let [entry] = stored.entries.as_slice() else {
        return Err(format!("one rope expected in the depot, saw {stored:?}").into());
    };
    require(
        stored.outcome == DepotOutcome::Moved
            && (entry.definition, entry.count) == (rope.get(), 1)
            && left + 1 == held,
        ("rope deposit", &stored, held, left),
    )?;
    let taken = depot_box(game, stored.town, DepotAction::Withdraw(entry.ordinal)).await?;
    game.watch(SETTLE).await?;
    let back = full_row_c02::count(&game.client, rope)?;
    require(
        taken.outcome == DepotOutcome::Moved && taken.entries.is_empty() && back == held,
        ("rope withdrawal", taken, held, back),
    )
}

/// A player who never chooses: dies on the island, wakes on the islet and takes the seagull.
pub(super) async fn seagull(steps: &mut Steps, game: &mut Game<'_>) {
    Box::pin(death(steps, game, false)).await;
    // npc/a_seagull.lua:108, 74, 88
    steps
        .check("seagull-words", 90, async {
            let actor = game.visit("oteryn:npc.a_seagull").await?;
            let heard = game
                .dialogue(
                    actor,
                    &[
                        ("hi", "Squawk!"),
                        (
                            "rookgaard",
                            "Squawk! Long time I visited that isle. Why do you ask? Do you wish \
                             to go there?",
                        ),
                        ("no", "Squawk! Wise decision perhaps."),
                    ],
                )
                .await;
            npc_lookup::say_goodbye(&mut game.client, actor).await?;
            heard
        })
        .await;
    // npc/a_seagull.lua:73-104: the destination, "yes", and "sure" as the last word.
    let left = steps
        .check("seagull-departure", 90, async {
            let before = game.kept().await?;
            let actor = game.visit("oteryn:npc.a_seagull").await?;
            game.talk(actor, "hi").await?;
            game.talk(actor, "rookgaard").await?;
            let warned = game.talk(actor, "yes").await?;
            evidence(&format!("A38_SEAGULL warning={warned:?}"));
            depart(game, actor, "sure").await?;
            let word_known = game.at()? == ROOKGAARD;
            if !word_known {
                depart(game, actor, "yes").await?;
            }
            game.require_at(ROOKGAARD)?;
            let after = game.kept().await?;
            let expected = Kept {
                at: ROOKGAARD,
                ..before
            };
            require(after == expected, ("passage expected", expected, after))?;
            Ok((warned, word_known))
        })
        .await;
    let Some((warned, word_known)) = left else {
        steps.blocked(
            &["seagull-warning", "seagull-home-town", "seagull-relog"],
            "seagull-departure",
        );
        return;
    };
    // npc/a_seagull.lua:78, 93, 98
    steps
        .check("seagull-warning", 1, async {
            const WARNING: &str = "Careful, it's a one-way ticket! Squawk! You can never come \
                 back here if you leave now! Are you SURE you want to go to Rookgaard?";
            let cue = [Cue::EffectAt(actor_at(ROOKGAARD), TELEPORT)];
            require(
                warned.iter().any(|line| plain(line) == WARNING)
                    && word_known
                    && game.log.says("Squawk! Then so be it.")
                    && game.log.seen.missing(&cue).is_empty(),
                (
                    "expected",
                    WARNING,
                    "the word sure, the farewell and effect 11; heard",
                    &warned,
                    word_known,
                    &game.log.seen,
                ),
            )
        })
        .await;
    // The passage to Rookgaard keeps the home town Newhaven by decision (BANK-0 §2,
    // durability/bank.rs:755-758); Crystal a_seagull.lua:96 sets Rookgaard.
    steps
        .check("seagull-home-town", 15, async {
            let stored = home_town(game.clients).await?;
            require(
                matches!(stored.0, None | Some(33)) && stored.1 == Some(3),
                ("expected home town 33 and a finished tutorial, saw", stored),
            )
        })
        .await;
    // TUTORIAL-1.md:89, step 1: a player without a vocation whose tutorial is departed starts on
    // the islet again at the next login; on_login_newhaven.lua:8-13 does the same.
    steps
        .check("seagull-relog", 120, async {
            let before = game.kept().await?;
            game.leave().await?;
            game.enter().await?;
            let after = game.kept().await?;
            let expected = Kept {
                at: ISLET,
                ..before
            };
            require(
                after == expected,
                ("relog without a vocation expected", expected, "saw", after),
            )
        })
        .await;
}
