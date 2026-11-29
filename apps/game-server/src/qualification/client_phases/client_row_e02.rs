//! E02 client replay capture: the NPC gold-to-platinum exchange changes the backpack coins.
//! Client owner: the CharacterInventory domain in `crates/session` (`Session::inventory`). The
//! replay consumes the incoming admission and inventory frames from this live session.
use super::*;
use oteryn_dev_client::client_runtime::npc_shop as runtime;
use oteryn_dev_client::{CharacterInventory, DevClientSession, EntityKind, EntityRef, SessionEvent};
use oteryn_protocol_oteryn::item_view;
use oteryn_protocol_oteryn::npc_service as wire;

// Global TibiaWiki (Kepar) documents his coin exchange at the Adventurers' Guild.
const BANKER: &str = "oteryn:npc.kepar";
const GOLD_ID: u32 = 3031;
const PLATINUM_ID: u32 = 3035;
const CRYSTAL_ID: u32 = 3043;
pub(super) const KEPAR_GREETING: &str = "Hi there. Our trophies are off-limits to you, but perhaps you want to access our banking service?";
const PROMPT: &str = "How many platinum coins would you like to get?";

pub(super) fn encoded_backpack(client: &DevClientSession) -> TestResult<Vec<u8>> {
    // The coin replays negotiate the backpack-only inventory capability.
    let mut inventory = client.inventory().cloned().ok_or("inventory absent")?;
    inventory.equipment.clear();
    item_view::encode_character_inventory(&inventory)
        .map_err(|error| format!("inventory encode: {error:?}").into())
}

pub(super) fn coin_refs() -> TestResult<[std::num::NonZeroU32; 3]> {
    let index = provisioning::item_index()?;
    Ok([
        provisioning::item_reference(&index, GOLD_ID)?,
        provisioning::item_reference(&index, PLATINUM_ID)?,
        provisioning::item_reference(&index, CRYSTAL_ID)?,
    ])
}

pub(super) fn backpack_coins(client: &DevClientSession, refs: [std::num::NonZeroU32; 3]) -> TestResult<[u64; 3]> {
    let inventory = client.inventory().ok_or("step=inventory observed=snapshot-absent")?;
    let mut counts = [0; 3];
    for entry in &inventory.entries {
        if let Some(index) = refs.iter().position(|reference| *reference == entry.item_definition_ref) {
            counts[index] += u64::from(entry.count.get());
        }
    }
    Ok(counts)
}

pub(super) async fn wait_coins(
    client: &mut DevClientSession,
    refs: [std::num::NonZeroU32; 3],
    expected: [u64; 3],
    step: &'static str,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    loop {
        let observed = backpack_coins(client, refs)?;
        if observed == expected {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step={step} observed=coin-delta-timeout:{observed:?} expected={expected:?}").into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
        client.take_events();
    }
}

pub(super) async fn talk(client: &mut DevClientSession, actor: EntityRef, text: &str) -> TestResult<wire::NpcConversation> {
    tokio::time::sleep(Duration::from_millis(260)).await;
    let command = client.next_command_id();
    let disposition = runtime::talk(
        client.session_mut(),
        &wire::NpcTalkIntent { npc_actor: actor, text: text.into() },
    )
    .await?;
    if disposition != wire::NpcIntentDisposition::Ok {
        let sequence = client.last_server_sequence();
        return Err(format!("step=talk-{text} command={command} sequence={sequence} observed=disposition:{disposition:?}").into());
    }
    let delta = client
        .session_mut()
        .read_gated_delta(wire::STATE_DOMAIN_NPC_CONVERSATION, 1)
        .await?;
    wire::decode_npc_conversation(&delta.payload)
        .map_err(|error| format!("step=talk-{text} observed=malformed-conversation:{error:?}").into())
}

fn npc_at_placement(
    entity: &oteryn_dev_client::WorldSpatialEntity,
    npc: &oteryn_world_bundle::npc::Npc,
) -> bool {
    entity.kind == EntityKind::Npc
        && npc.placements.iter().any(|placement| {
            entity.position.x == i32::from(placement.x)
                && entity.position.y == i32::from(placement.y)
                && entity.position.floor == -i16::from(placement.floor)
        })
}

fn visible_npc(client: &DevClientSession, npc: &oteryn_world_bundle::npc::Npc) -> Option<EntityRef> {
    client.world_entities()?.iter().find(|entity| npc_at_placement(entity, npc)).map(|entity| entity.entity)
}

fn visible_kepar<'a>(
    entities: impl Iterator<Item = &'a oteryn_dev_client::WorldSpatialEntity>,
    banker: &oteryn_world_bundle::npc::Npc,
) -> TestResult<EntityRef> {
    let mut at_placement = entities.filter(|entity| npc_at_placement(entity, banker));
    let actor = at_placement.next().ok_or("step=walk-npc observed=kepar-not-visible")?;
    if at_placement.next().is_some() {
        return Err("step=walk-npc observed=ambiguous-kepar-placement".into());
    }
    let shown = actor.display_name.as_ref().and_then(|name| name.as_str().ok());
    if shown != Some("Kepar") {
        return Err(format!("step=walk-npc observed=banker-name:{shown:?} expected=Kepar").into());
    }
    Ok(actor.entity)
}

pub(super) async fn approach(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npc: &oteryn_world_bundle::npc::Npc,
) -> TestResult<EntityRef> {
    let path = npc_approach_path(client, world, npc)
        .await?
        .ok_or_else(|| format!("step=walk-npc observed=no-route:{}", npc.key))?;
    approach_along(client, world, npc, &path).await
}

async fn approach_along(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npc: &oteryn_world_bundle::npc::Npc,
    path: &[StepDirection],
) -> TestResult<EntityRef> {
    let from = client.world_spatial().actor_position;
    evidence(&format!(
        "E02_ROUTE npc={} from={from:?} steps={}",
        npc.key,
        path.len()
    ));
    walk(client, world, path).await?;
    visible_npc(client, npc)
        .ok_or_else(|| format!("step=walk-npc observed=actor-not-visible:{}", npc.key).into())
}

fn reject_route_mutations(events: Vec<SessionEvent>) -> TestResult {
    for event in events {
        if matches!(event, SessionEvent::Inventory(_) | SessionEvent::ContainerViews(_)
            | SessionEvent::NpcConversation(_) | SessionEvent::InventoryCapacity(_)
            | SessionEvent::OpenContainer(_)) {
            return Err(format!("unexpected E02 route publication: {event:?}").into());
        }
    }
    Ok(())
}

pub(super) async fn find_exchange_npc(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    book: &crate::gameplay_transport::NpcTalkBook,
) -> TestResult<(EntityRef, String)> {
    let banker = npcs
        .npcs
        .iter()
        .find(|npc| npc.key == BANKER)
        .filter(|npc| book.get(&npc.key).is_some_and(|entry| entry.bank()))
        .ok_or_else(|| {
            format!("step=find-exchange-npc observed=missing-authored-banker:{BANKER}")
        })?;
    let path = npc_approach_path(client, world, banker)
        .await?
        .filter(|path| !path.is_empty())
        .ok_or("step=walk-npc observed=no-discriminating-route")?;
    for direction in path {
        let before = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, before, direction)
            .filter(|landing| *landing != before)
            .ok_or("step=walk-npc observed=no-discriminating-landing")?;
        harness_support::route_step(client, direction, expected).await?;
        verdict::Harness::global().progress("walk");
        reject_route_mutations(client.take_events())?;
    }
    let entities = client.world_entities().ok_or("step=walk-npc observed=no-entity-view")?;
    let actor = visible_kepar(entities.iter(), banker)?;
    evidence(&format!("E02_BANKER_IDENTITY name=Kepar actor={actor:?}"));
    Ok((actor, banker.key.clone()))
}

pub(super) const GOLD_PROMPT: &str = PROMPT;
pub(super) const COMPLETE: &str = "Here you are.";
pub(super) const PLATINUM_DESTINATION: &str =
    "Would you like to change your platinum coins into gold or crystal?";

pub(super) fn require_dialogue(reply: &wire::NpcConversation, actor: EntityRef, expected: &str) -> TestResult {
    if reply.open != Some((actor, wire::NpcConversationState::Open)) || reply.lines != [expected] {
        return Err(format!("E02 dialogue expected={expected:?} observed={reply:?}").into());
    }
    Ok(())
}

fn require_coin_appearances(
    inventory: &CharacterInventory,
    refs: [std::num::NonZeroU32; 3],
) -> TestResult {
    for entry in &inventory.entries {
        if let Some(index) = refs.iter().position(|reference| *reference == entry.item_definition_ref) {
            let expected = [GOLD_ID, PLATINUM_ID, CRYSTAL_ID][index];
            if u32::from(entry.appearance_id) != expected {
                return Err(format!(
                    "E02 coin appearance for item {} expected {expected}, observed {}",
                    entry.item_definition_ref, entry.appearance_id
                ).into());
            }
        }
    }
    Ok(())
}

pub(super) fn balance_line(balance: u64) -> String {
    format!("Your account balance is {balance} gold.")
}

fn unrelated_inventory(
    mut inventory: CharacterInventory,
    refs: [std::num::NonZeroU32; 3],
    relog: bool,
) -> CharacterInventory {
    inventory
        .entries
        .retain(|item| !refs.contains(&item.item_definition_ref));
    if relog {
        // The wire contract assigns handles per session. Compare every other field across relog.
        for item in inventory
            .main_backpack
            .iter_mut()
            .chain(inventory.entries.iter_mut())
            .chain(
                inventory
                    .equipment
                    .iter_mut()
                    .map(|equipment| &mut equipment.item),
            )
        {
            item.handle = std::num::NonZeroU64::MIN;
        }
    }
    inventory
}

fn require_custody(
    expected_coins: [u64; 3],
    expected_bank: u64,
    coins: [u64; 3],
    bank: u64,
    collateral: bool,
) -> TestResult {
    if coins != expected_coins || bank != expected_bank || collateral {
        return Err(format!(
            "E02 custody expected_coins={expected_coins:?} observed_coins={coins:?} expected_bank={expected_bank} observed_bank={bank} collateral={collateral}"
        ).into());
    }
    Ok(())
}

const COIN_KEYS: [&str; 3] = [
    "oteryn:item.tibia.i3031",
    "oteryn:item.tibia.i3035",
    "oteryn:item.tibia.i3043",
];

type DurableItem = (String, i32, String, i64, Option<String>, String, serde_json::Value);

async fn durable_backpack(clients: &SeamClients<'_>) -> TestResult<Vec<DurableItem>> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_as(
        "WITH RECURSIVE placements AS (
             SELECT e.item_instance_id, e.parent_item_instance_id, e.placement_ordinal::text
             FROM game_item_container_entries e
             WHERE e.character_id=encode($1,'hex')::uuid AND e.world_id=encode($2,'hex')::uuid
             UNION ALL
             SELECT n.item_instance_id, n.parent_item_instance_id, n.placement_ordinal::text
             FROM game_item_nested_entries n
             WHERE n.world_id=encode($2,'hex')::uuid
         ), carried AS (
             SELECT b.item_instance_id, 0 AS depth, NULL::uuid AS parent_item_instance_id,
                    'backpack'::text AS placement_ordinal
             FROM game_item_container_slots b
             WHERE b.character_id=encode($1,'hex')::uuid AND b.world_id=encode($2,'hex')::uuid
             UNION ALL
             SELECT e.item_instance_id, 0, NULL::uuid, 'equipment:' || e.slot::text
             FROM game_character_equipment_slots e
             WHERE e.character_id=encode($1,'hex')::uuid AND e.world_id=encode($2,'hex')::uuid
             UNION ALL
             SELECT n.item_instance_id, c.depth+1, n.parent_item_instance_id, n.placement_ordinal
             FROM carried c JOIN placements n ON n.parent_item_instance_id=c.item_instance_id
             WHERE c.depth<8
         )
         SELECT i.item_instance_id::text, c.depth,
                i.definition_production_key, i.quantity, c.parent_item_instance_id::text, c.placement_ordinal, to_jsonb(i)
         FROM carried c JOIN game_item_instances i USING (item_instance_id)
         WHERE i.lifecycle=1 ORDER BY i.item_instance_id",
    )
    .bind(clients.characters[1].as_slice())
    .bind(clients.world.as_slice())
    .fetch_all(&mut database)
    .await?)
}

async fn committed_capacity(
    clients: &SeamClients<'_>,
    items: &[DurableItem],
) -> TestResult<(u64, u64)> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT p.level, coalesce(b.vocation, 'none') FROM game_character_progression_state p
         LEFT JOIN game_character_build_state b USING (character_id)
         WHERE p.character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[1].as_slice())
    .fetch_one(&mut database).await?;
    if vocation != "knight" || level != 1 {
        return Err(format!("unexpected E02 capacity precondition: {vocation} level {level}").into());
    }
    // The pinned Newhaven capacity reference gives 600 oz for this level-one knight.
    let capacity = 60_000;
    let mut carried = 0;
    for (_, _, key, quantity, _, _, _) in items {
        // Centi-ounce weights from the TibiaWiki item pages for the starter kit and coins.
        let weight = match key.strip_prefix("oteryn:item.tibia.i") {
            Some("3031" | "3035" | "3043") => 10,
            Some("266" | "268") => 270, // Health and Mana Potions
            Some("2854" | "3003" | "3559") => 1800, // Backpack, Rope, Leather Legs
            Some("3272") => 1500, // Rapier
            Some("3355") => 2200, // Leather Helmet
            Some("34017") => 500, // Torch
            Some("3412") => 4000, // Wooden Shield
            Some("3457") => 3500, // Shovel
            Some("3552") => 900, // Leather Boots
            Some("3561") => 2400, // Jacket
            Some("3578") => 520, // Fish
            _ => return Err(format!("E02 has no independent weight for {key}").into()),
        };
        carried += weight * u64::try_from(*quantity)?;
    }
    Ok((capacity, carried))
}

async fn require_first_capacity(client: &mut DevClientSession, total: u64, carried: u64) -> TestResult {
    use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
    let sequence = client.last_server_sequence() + 1;
    let expected = InventoryCapacity::from_carried(total, carried).ok_or("invalid E02 capacity")?;
    match client.session_mut().read_pushed_event().await? {
        SessionEvent::InventoryCapacity(delta)
            if delta.server_sequence == sequence && delta.value == expected => {
                evidence(&format!("E02_ADMISSION_CAPACITY sequence={sequence} total={} free={}", expected.capacity, expected.free));
                Ok(())
            }
        observed => Err(format!("first E02 publication expected {expected:?} at {sequence}, got {observed:?}").into()),
    }
}

pub(super) async fn check_relog_capacity(client: &mut DevClientSession, clients: &SeamClients<'_>) -> TestResult {
    let (total, carried) = committed_capacity(clients, &durable_backpack(clients).await?).await?;
    require_first_capacity(client, total, carried).await
}

pub(super) struct ExchangeProof {
    refs: [std::num::NonZeroU32; 3],
    inventory: CharacterInventory,
    durable_other: Vec<DurableItem>,
    pub(super) coins: [u64; 3],
    pub(super) bank: u64,
    checkpoints: String,
    character: [u8; 16],
}

impl ExchangeProof {
    pub(super) async fn start(
        client: &mut DevClientSession,
        clients: &SeamClients<'_>,
        refs: [std::num::NonZeroU32; 3],
        coins: [u64; 3],
    ) -> TestResult<Self> {
        let inventory = client
            .inventory()
            .cloned()
            .ok_or("E02 initial inventory absent")?;
        if inventory.main_backpack.is_none() {
            return Err("E02 starter backpack absent".into());
        }
        let durable = durable_backpack(clients).await?;
        let (capacity, carried) = committed_capacity(clients, &durable).await?;
        let durable_other = durable.into_iter()
            .filter(|(_, _, item, _, _, _, _)| !COIN_KEYS.contains(&item.as_str()))
            .collect();
        let mut proof = Self {
            refs,
            inventory,
            durable_other,
            coins,
            bank: 0,
            character: clients.characters[1],
            checkpoints: format!("refs={},{},{}\ncapacity={capacity},{carried},{}\n", refs[0], refs[1], refs[2], client.last_server_sequence() + 1),
        };
        proof.check(client, clients, false).await?;
        proof.checkpoint(client, 0);
        require_first_capacity(client, capacity, carried).await?;
        Ok(proof)
    }

    pub(super) async fn check(
        &self,
        client: &DevClientSession,
        clients: &SeamClients<'_>,
        relog: bool,
    ) -> TestResult {
        let coins = backpack_coins(client, self.refs)?;
        let bank = super::full_row_e06::bank_balance(clients, 1).await?;
        let inventory = client.inventory().cloned().ok_or("E02 inventory absent")?;
        require_coin_appearances(&inventory, self.refs)?;
        let collateral = unrelated_inventory(inventory, self.refs, relog)
            != unrelated_inventory(self.inventory.clone(), self.refs, relog);
        require_custody(self.coins, self.bank, coins, bank, collateral)?;
        let mut other = Vec::new();
        let mut durable_stacks = Vec::new();
        for item in durable_backpack(clients).await? {
            let (id, depth, key, quantity, _, _, _) = &item;
            if let Some(denomination) = COIN_KEYS.iter().position(|&coin| coin == key.as_str()) {
                if *depth != 1 {
                    return Err(format!("E02 unexpected nested coin {id} at depth {depth}").into());
                }
                durable_stacks.push((denomination, u64::try_from(*quantity)?));
            } else {
                other.push(item);
            }
        }
        let mut visible_stacks: Vec<_> = client.inventory().ok_or("E02 inventory absent")?
            .entries.iter().filter_map(|entry| {
                self.refs.iter()
                    .position(|reference| *reference == entry.item_definition_ref)
                    .map(|denomination| (denomination, u64::from(entry.count.get())))
            }).collect();
        durable_stacks.sort_unstable();
        visible_stacks.sort_unstable();
        if other != self.durable_other || durable_stacks != visible_stacks {
            return Err(format!("E02 PostgreSQL custody mismatch: durable_coins={durable_stacks:?} client_coins={visible_stacks:?} collateral={}", other != self.durable_other).into());
        }
        Ok(())
    }

    fn checkpoint(&mut self, client: &DevClientSession, confirmation: u64) {
        use std::fmt::Write as _;
        let [gold, platinum, crystal] = self.coins;
        let _ = writeln!(
            self.checkpoints,
            "checkpoint={},{confirmation},{gold},{platinum},{crystal}",
            client.last_server_sequence()
        );
    }

    fn check_publications(
        &self,
        client: &mut DevClientSession,
        expected_inventory: usize,
    ) -> TestResult<bool> {
        let mut inventory = 0;
        let mut capacity = false;
        for event in client.take_events() {
            match event {
                SessionEvent::Inventory(delta) => {
                    inventory += 1;
                    if Some(&delta.value) != client.inventory() {
                        return Err(format!("E02 intermediate inventory publication at {}", delta.server_sequence).into());
                    }
                }
                SessionEvent::InventoryCapacity(_) => capacity = true,
                SessionEvent::NpcConversation(delta) => {
                    return Err(format!("E02 unsolicited NPC reply at {}", delta.server_sequence).into());
                }
                SessionEvent::OpenContainer(delta) => {
                    return Err(format!("E02 unsolicited open container publication at {}", delta.server_sequence).into());
                }
                SessionEvent::ContainerViews(delta) => {
                    return Err(format!("E02 unsolicited container publication at {}", delta.server_sequence).into());
                }
                _ => {}
            }
        }
        if inventory != expected_inventory {
            return Err(format!("E02 expected {expected_inventory} inventory publications, observed {inventory}").into());
        }
        Ok(capacity)
    }

    pub(super) async fn logout(
        &self,
        client: &mut DevClientSession,
        clients: &SeamClients<'_>,
    ) -> TestResult {
        harness_support::asserted_logout(client, clients.url).await?;
        self.check_publications(client, 0)?;
        Ok(())
    }

    pub(super) async fn prompts(
        &mut self,
        client: &mut DevClientSession,
        clients: &SeamClients<'_>,
        actor: EntityRef,
        words: &[(&str, &str)],
    ) -> TestResult {
        for &(word, expected) in words {
            self.check(client, clients, false).await?;
            let inventory = client.inventory().cloned();
            let reply = talk(client, actor, word).await?;
            require_dialogue(&reply, actor, expected)?;
            client.service_liveness(Duration::from_millis(25)).await?;
            self.check_publications(client, 0)?;
            self.check(client, clients, false).await?;
            if client.inventory() != inventory.as_ref() {
                return Err(
                    format!("E02 inventory mutated before confirmation after {word:?}").into(),
                );
            }
            self.record_reply(client, expected)?;
            self.checkpoint(client, 0);
        }
        Ok(())
    }

    async fn check_exchange_receipt(
        &self,
        client: &DevClientSession,
        clients: &SeamClients<'_>,
        actor: EntityRef,
        command: u64,
        before: [u64; 3],
    ) -> TestResult {
        let (source, target) = match (0..3).find(|&index| before[index] > self.coins[index])
            .zip((0..3).find(|&index| before[index] < self.coins[index])) {
            Some((source, target)) => (source, target),
            None => return Err("confirmed coin exchange lacks an input and an output".into()),
        };
        let debit = before[source] - self.coins[source];
        let credit = self.coins[target] - before[target];
        let (exchange, amount): (i16, u64) = match (source, target) {
            (0, 1) => (1, credit),
            (1, 0) => (2, debit),
            (1, 2) => (3, credit),
            (2, 1) => (4, debit),
            _ => return Err("unexpected E02 denomination pair".into()),
        };
        let mut database = sqlx::PgConnection::connect(clients.url).await?;
        let receipt: (i64, i64, bool, bool) = sqlx::query_as(
            "SELECT
                coalesce((SELECT sum((line->>'count')::bigint) FROM jsonb_array_elements(inputs) line),0)::bigint,
                coalesce((SELECT sum((line->>'count')::bigint) FROM jsonb_array_elements(outputs) line),0)::bigint,
                NOT EXISTS(SELECT FROM jsonb_array_elements(inputs) line
                           WHERE line->'before'->>'definition_production_key' IS DISTINCT FROM $9),
                NOT EXISTS(SELECT FROM jsonb_array_elements(outputs) line
                           WHERE line->>'key' IS DISTINCT FROM $10)
             FROM game_coin_exchange_receipts
             WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::numeric
               AND character_id=encode($3,'hex')::uuid AND world_id=encode($4,'hex')::uuid
               AND npc_identity=$5 AND npc_generation=$6::numeric AND npc_key='oteryn:npc.kepar'
               AND exchange=$7 AND amount=$8::numeric AND result=1",
        )
        .bind(client.join_snapshot().game_session_id.as_bytes().as_slice())
        .bind(command.to_string())
        .bind(clients.characters[1].as_slice())
        .bind(clients.world.as_slice())
        .bind(actor.identity.as_slice())
        .bind(actor.generation.to_string())
        .bind(exchange)
        .bind(amount.to_string())
        .bind(COIN_KEYS[source])
        .bind(COIN_KEYS[target])
        .fetch_one(&mut database).await?;
        if receipt != (i64::try_from(debit)?, i64::try_from(credit)?, true, true) {
            return Err(format!("E02 coin lineage mismatch for command {command}: {receipt:?}").into());
        }
        Ok(())
    }

    pub(super) async fn confirm(
        &mut self,
        client: &mut DevClientSession,
        clients: &SeamClients<'_>,
        actor: EntityRef,
        expected: &str,
        coins: [u64; 3],
        bank: u64,
    ) -> TestResult {
        self.check(client, clients, false).await?;
        let inventory = client.inventory().cloned();
        let before = self.coins;
        let unchanged_coins = before == coins;
        let confirmation = client.next_command_id();
        let reply = talk(client, actor, "yes").await?;
        require_dialogue(&reply, actor, expected)?;
        let published_capacity = self.check_publications(client, usize::from(!unchanged_coins))?;
        let changed_weight = self.coins.iter().sum::<u64>() != coins.iter().sum::<u64>();
        if changed_weight != published_capacity {
            return Err(format!("E02 confirmation {confirmation} unexpected capacity publication: expected={changed_weight} observed={published_capacity}").into());
        }
        self.coins = coins;
        self.bank = bank;
        self.check(client, clients, false).await?;
        if unchanged_coins && client.inventory() != inventory.as_ref() {
            return Err("E02 refused confirmation changed inventory".into());
        }
        if expected == COMPLETE {
            self.check_exchange_receipt(client, clients, actor, confirmation, before).await?;
        }
        self.record_reply(client, expected)?;
        self.checkpoint(client, confirmation);
        Ok(())
    }

    fn record_reply(&mut self, client: &DevClientSession, expected: &str) -> TestResult {
        use std::fmt::Write as _;
        writeln!(self.checkpoints, "reply={}", serde_json::to_string(&(
            client.next_command_id().checked_sub(1).ok_or("missing NPC command id")?,
            expected,
            self.coins,
        ))?)?;
        Ok(())
    }

    pub(super) fn write_capture(
        self,
        variant: &str,
        frames: Option<(Vec<u8>, Vec<u8>)>,
        session_id: String,
        sequence: u64,
    ) -> TestResult<String> {
        let root = std::env::var_os("E02_CAPTURE_DIR")
            .ok_or("E02 replay capture directory missing")?;
        let root = Path::new(&root);
        use std::io::Write as _;
        use sha2::{Digest, Sha256};
        let (frames, commands) = frames.filter(|(frames, commands)| !frames.is_empty() && !commands.is_empty())
            .ok_or("E02 capture empty or overflowed")?;
        let metadata = format!("session={session_id}\nafter_sequence={sequence}\ncharacter={}\n{}",
            uuid_text(&self.character), self.checkpoints);
        let mut hashes = Vec::new();
        for (extension, bytes) in [("frames", frames.as_slice()), ("commands", commands.as_slice()), ("txt", metadata.as_bytes())] {
            std::fs::File::create_new(root.join(format!("e02-{variant}.{extension}")))?
                .write_all(bytes)?;
            hashes.push(Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect::<String>());
        }
        evidence(&format!("E02_CAPTURE_SEAL variant={variant} hashes={}", hashes.join(",")));
        Ok(format!("session={session_id} sequence={sequence}"))
    }
}

pub(super) fn gold_quote(amount: u64) -> String {
    format!(
        "So you would like me to change {} of your gold coins into {amount} platinum coins?",
        amount * 100
    )
}

pub(super) async fn greet(
    proof: &mut ExchangeProof,
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    actor: EntityRef,
) -> TestResult {
    proof.prompts(client, clients, actor, &[("hi", KEPAR_GREETING)]).await
}

pub(super) async fn seed_coin_profile(
    clients: &SeamClients<'_>,
    row: &str,
    name: &str,
    tag: u8,
    refs: [std::num::NonZeroU32; 3],
) -> TestResult<Vec<[u8; 16]>> {
    mod hunt_route {
        use super::*;
        include!("qualification_hunt_route.rs");
    }

    let mut characters = clients.characters.to_vec();
    evidence(&format!("FIXTURE row={row} bootstrap={name:?} vocation=Knight"));
    characters[1] = hunt_route::qualification_character_once(clients, 1, tag, name, "Knight").await?;
    let dedicated = SeamClients {
        characters: &characters,
        ..*clients
    };
    let mut client = connect_world(&dedicated, tag).await?;
    let before = backpack_coins(&client, refs)?;
    if before != [50, 0, 0] {
        return Err(format!("E02 starter gold expected [50, 0, 0], observed {before:?}").into());
    }
    character_prep::declare_seeded(
        row,
        "100 carried gold coins",
        "complete the 50-coin starter balance on the dedicated character",
    );
    // The fixture accepts at most 20 per ordinary named profile and replays
    // identical claims in one session, so use three distinct grants totaling 50.
    for count in [11, 19, 20] {
        evidence(&format!("FIXTURE row={row} item={GOLD_ID} count={count}"));
        character_prep::grant_item(&client, GOLD_ID, count).await?;
    }
    if row == "E02.full" {
        character_prep::declare_seeded(
            row,
            "9900 gold in platinum denominations",
            "fund the initial crystal purchase without seeding the crystal output",
        );
        for count in [9, 16, 17, 18, 19, 20] {
            evidence(&format!("FIXTURE row={row} item={PLATINUM_ID} count={count}"));
            character_prep::grant_item(&client, PLATINUM_ID, count).await?;
        }
    }
    harness_support::asserted_logout(&mut client, dedicated.url).await?;
    Ok(characters)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let refs = coin_refs()?;
    use oteryn_dev_client::native_session::test_support::capture_exchange;

    let characters =
        seed_coin_profile(clients, "E02.client", "Coin Exchange Capture", 0x33, refs).await?;
    let dedicated = SeamClients {
        characters: &characters,
        ..*clients
    };
    let (exchange_result, frames) = capture_exchange(async {
        let mut client = connect_world(&dedicated, 0x33).await?;
        let mut proof = ExchangeProof::start(&mut client, &dedicated, refs, [100, 0, 0]).await?;
        let talk_book = full_e2ef20::qualification_npc_talk_book(&mut client).await?;
        let (actor, npc_key) =
            find_exchange_npc(&mut client, world, &metadata.npcs, &talk_book).await?;
        proof.prompts(&mut client, &dedicated, actor, &[("hi", KEPAR_GREETING)]).await?;
        let balance = balance_line(proof.bank);
        proof.prompts(&mut client, &dedicated, actor, &[("balance", &balance)]).await?;
        proof
            .prompts(
                &mut client,
                &dedicated,
                actor,
                &[("change gold", GOLD_PROMPT), ("1 platinum", &gold_quote(1))],
            )
            .await?;
        let bank = proof.bank;
        proof
            .confirm(&mut client, &dedicated, actor, COMPLETE, [0, 1, 0], bank)
            .await?;
        proof.prompts(&mut client, &dedicated, actor, &[("balance", &balance)]).await?;
        let old_session = client.join_snapshot().game_session_id;
        let sequence = client.last_server_sequence();
        proof.logout(&mut client, &dedicated).await?;
        TestResult::Ok((old_session, sequence, actor, npc_key, proof))
    })
    .await;
    let (old_session, sequence, actor, npc_key, proof) = exchange_result?;
    let session_id = uuid_text(old_session.as_bytes());
    let mut fresh = connect_world(&dedicated, 0x33).await?;
    check_relog_capacity(&mut fresh, &dedicated).await?;
    proof.check(&fresh, &dedicated, true).await?;
    if fresh.join_snapshot().game_session_id == old_session {
        return Err("step=client-capture-relogin observed=session-reused".into());
    }
    let greeting = talk(&mut fresh, actor, "hi").await?;
    require_dialogue(&greeting, actor, KEPAR_GREETING)?;
    let balance = talk(&mut fresh, actor, "balance").await?;
    require_dialogue(&balance, actor, &balance_line(proof.bank))?;
    proof.check(&fresh, &dedicated, true).await?;
    proof.logout(&mut fresh, &dedicated).await?;
    let binding = proof.write_capture("client", frames, session_id, sequence)?;
    Ok(format!(
        "npc={npc_key} before=[100, 0, 0] after=[0, 1, 0] relog=[0, 1, 0] {binding}"
    ))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(150), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=E02.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=E02.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=E02.client status=FAIL evidence=timeout"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kepar_rejects_generic_greeting_and_incorrect_balance() {
        let actor = EntityRef { identity: [1; 16], generation: 1 };
        let mut reply = wire::NpcConversation {
            open: Some((actor, wire::NpcConversationState::Open)),
            lines: vec!["Yes? What may I do for you, Coin Exchange Capture? Bank business, perhaps?".into()],
        };
        assert!(require_dialogue(&reply, actor, KEPAR_GREETING).is_err());
        reply.lines = vec![KEPAR_GREETING.into()];
        assert!(require_dialogue(&reply, actor, KEPAR_GREETING).is_ok());
        reply.lines = vec![balance_line(0)];
        assert!(require_dialogue(&reply, actor, &balance_line(100)).is_err());
        reply.lines = vec![balance_line(100)];
        assert!(require_dialogue(&reply, actor, &balance_line(100)).is_ok());
    }

    #[test]
    fn coin_appearance_rejects_correct_definition_with_wrong_sprite() -> TestResult {
        let refs = [31, 35, 37].map(|reference| std::num::NonZeroU32::new(reference).unwrap_or(std::num::NonZeroU32::MIN));
        let mut inventory = CharacterInventory::default();
        inventory.entries.push(item_view::ItemEntry {
            appearance_id: 3031,
            item_definition_ref: refs[1],
            handle: item_view::ItemHandle::new(1).ok_or("invalid test handle")?,
            count: std::num::NonZeroU32::MIN,
            sub_type: 0,
        });
        assert!(require_coin_appearances(&inventory, refs).is_err());
        inventory.entries[0].appearance_id = 3035;
        assert!(require_coin_appearances(&inventory, refs).is_ok());
        Ok(())
    }

    #[test]
    fn same_tile_bankers_require_live_kepar_identity() -> TestResult {
        use oteryn_protocol_oteryn::entity_names::EntityDisplayName;
        use oteryn_protocol_oteryn::world_spatial::ActorPosition;
        use oteryn_protocol_oteryn::world_spatial_entities::EntityDetail;
        use oteryn_world_bundle::npc::{Direction, Npc, Placement};

        let banker = Npc {
            key: BANKER.into(),
            placements: vec![Placement { x: 10, y: 20, floor: 7, direction: Direction::North }],
        };
        let mut actor = oteryn_dev_client::WorldSpatialEntity {
            entity: EntityRef { identity: [1; 16], generation: 1 },
            kind: EntityKind::Npc,
            position: ActorPosition { x: 10, y: 20, floor: -7 },
            motion: None,
            display_name: Some(EntityDisplayName::new("Kepar").map_err(|_| "invalid test name")?),
            detail: EntityDetail::Actor { direction: StepDirection::North, appearance_ref: 0, health_percent: 100 },
        };
        assert_eq!(visible_kepar([&actor].into_iter(), &banker)?, actor.entity);
        let mut substitute = actor;
        substitute.entity.identity = [2; 16];
        substitute.display_name = Some(EntityDisplayName::new("Rokyn").map_err(|_| "invalid test name")?);
        assert!(npc_at_placement(&substitute, &banker));
        assert!(visible_kepar([&substitute].into_iter(), &banker).is_err());
        assert!(visible_kepar([&substitute, &actor].into_iter(), &banker).is_err());
        actor.display_name = None;
        assert!(visible_kepar([&actor].into_iter(), &banker).is_err());
        Ok(())
    }

    #[test]
    fn exact_dialogue_rejects_contradictory_lines() {
        let actor = EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        let mut reply = wire::NpcConversation {
            open: Some((actor, wire::NpcConversationState::Open)),
            lines: vec![COMPLETE.into()],
        };
        assert!(require_dialogue(&reply, actor, COMPLETE).is_ok());
        reply.lines.push("I could not change your coins.".into());
        assert!(require_dialogue(&reply, actor, COMPLETE).is_err());
    }

    #[test]
    fn e02_custody_rejects_early_conversion_bank_credit_and_collateral() {
        let gold = [100, 0, 0];
        let platinum = [0, 1, 0];
        assert!(require_custody(gold, 0, gold, 0, false).is_ok());
        assert!(require_custody(gold, 0, platinum, 0, false).is_err());
        assert!(require_custody(platinum, 0, platinum, 100, false).is_err());
        assert!(require_custody(platinum, 0, platinum, 0, true).is_err());
        assert!(require_custody([100, 100, 0], 0, [100, 1, 0], 0, false).is_err());
        assert!(require_custody([100, 0, 1], 0, [100, 0, 0], 0, false).is_err());
    }
}

#[cfg(test)]
#[path = "client_row_e02_replay.rs"]
mod shipped_replay;
