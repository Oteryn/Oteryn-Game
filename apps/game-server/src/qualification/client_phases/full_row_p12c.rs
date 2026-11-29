//! P12c — Cyclopedia character information and recent death/PvP-kill history.
//!
//! Record a real Open PvP kill with the level-eight fixture pair, verify the
//! victim's temple respawn and relog, and query the same victim before and after
//! the VIP consent flow, requiring a typed denial before consent. Check the
//! attacker's level and offset page, then
//! observe a PvE death and verify the attacker's history after a fresh admission.
use super::client_row_p12c::connect_p12c_pvp;
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::character_info as info;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Page {
    level: u64,
    experience: u64,
    counters: [u64; 6],
    deaths: u16,
    pvp_kills: u16,
}

fn decode_page(bytes: &[u8], limit: u8) -> TestResult<Page> {
    if bytes.first() != Some(&0) || bytes.len() < 71 {
        return Err(format!(
            "step character-info decode: malformed header/length={}",
            bytes.len()
        )
        .into());
    }
    let mut values = [0u64; 8];
    for (index, value) in values.iter_mut().enumerate() {
        let raw = i64::from_le_bytes(bytes[1 + index * 8..9 + index * 8].try_into()?);
        *value =
            u64::try_from(raw).map_err(|_| "step character-info decode: negative summary value")?;
    }
    let deaths = u16::from_le_bytes(bytes[65..67].try_into()?);
    let pvp_kills = u16::from_le_bytes(bytes[67..69].try_into()?);
    let title_count = usize::from(bytes[69]);
    if deaths > u16::from(limit)
        || pvp_kills > u16::from(limit)
        || title_count > info::TITLE_COUNT
        || bytes.len() != 71 + title_count
    {
        return Err(format!("step character-info decode: unbounded/trailing reply deaths={deaths} kills={pvp_kills} titles={title_count} len={}", bytes.len()).into());
    }
    let earned = &bytes[70..70 + title_count];
    if earned
        .iter()
        .any(|raw| info::CharacterTitle::from_id(*raw).is_none())
        || earned
            .iter()
            .enumerate()
            .any(|(at, raw)| earned[..at].contains(raw))
    {
        return Err("step character-info decode: invalid/duplicate title".into());
    }
    let selected = bytes[70 + title_count];
    if selected != 0 && !earned.contains(&selected) {
        return Err("step character-info decode: selected title is not earned".into());
    }
    Ok(Page {
        level: values[0],
        experience: values[1],
        counters: values[2..8].try_into()?,
        deaths,
        pvp_kills,
    })
}

fn encode(operation: info::CharacterInfoOperation) -> Vec<u8> {
    let mut bytes = Vec::new();
    match operation {
        info::CharacterInfoOperation::QuerySelf(page) => {
            bytes.push(0);
            bytes.extend_from_slice(&page.offset.to_le_bytes());
            bytes.push(page.limit);
        }
        info::CharacterInfoOperation::QueryVisible { character, page } => {
            bytes.push(1);
            bytes.extend_from_slice(&character);
            bytes.extend_from_slice(&page.offset.to_le_bytes());
            bytes.push(page.limit);
        }
        _ => {}
    }
    bytes
}

#[derive(PartialEq, Eq)]
pub(super) struct StableCustody {
    capacity: harness_support::CapacityCheckpoint,
    inventory: Option<oteryn_protocol_oteryn::item_view::CharacterInventory>,
    open: Option<oteryn_protocol_oteryn::item_view::OpenContainer>,
    views: Option<oteryn_protocol_oteryn::container_tree::ContainerViews>,
}

impl StableCustody {
    fn read(client: &mut DevClientSession) -> Self {
        Self {
            capacity: harness_support::CapacityCheckpoint::read(client),
            inventory: client.inventory().cloned(),
            open: client.open_container().cloned(),
            views: client.session_mut().container_views().cloned(),
        }
    }

    pub(super) fn begin(client: &mut DevClientSession) -> Self {
        client.take_events();
        Self::read(client)
    }

    pub(super) fn verify(&self, client: &mut DevClientSession, step: &str) -> TestResult {
        self.drain(client, step, false).map(drop)
    }

    pub(super) fn drain(
        &self,
        client: &mut DevClientSession,
        step: &str,
        allow_same_snapshot: bool,
    ) -> TestResult<Vec<SessionEvent>> {
        self.drain_with_capacity(
            client,
            step,
            allow_same_snapshot,
            &mut self.capacity_assertions()?,
            &mut None,
        )
    }

    fn capacity_assertions(&self) -> TestResult<harness_support::CapacityAssertions> {
        harness_support::CapacityAssertions::after_baseline(self.capacity)
    }

    fn drain_with_capacity(
        &self,
        client: &mut DevClientSession,
        step: &str,
        allow_same_snapshot: bool,
        capacity: &mut harness_support::CapacityAssertions,
        change: &mut Option<harness_support::CapacityChange>,
    ) -> TestResult<Vec<SessionEvent>> {
        let duplicates = client.take_duplicate_outcomes();
        if !duplicates.is_empty() {
            return Err(format!(
                "P12c {step}: unexpected duplicate command outcomes {duplicates:?}"
            )
            .into());
        }
        let events = client.take_events();
        for event in &events {
            if capacity.observe_event(event, change)? {
                continue;
            }
            let unchanged = match event {
                SessionEvent::Inventory(delta) => self.inventory.as_ref() == Some(&delta.value),
                SessionEvent::OpenContainer(delta) => self.open.as_ref() == Some(&delta.value),
                SessionEvent::ContainerViews(delta) => self.views.as_ref() == Some(&delta.value),
                _ => continue,
            };
            if !allow_same_snapshot || !unchanged {
                return Err(format!("P12c {step}: unexpected custody frame {event:?}").into());
            }
        }
        let mut current = Self::read(client);
        capacity.check_snapshot(current.capacity)?;
        current.capacity = self.capacity;
        if self != &current {
            return Err(format!("P12c {step}: inventory or container custody changed").into());
        }
        Ok(events)
    }
}

async fn query(client: &mut DevClientSession, offset: u16, limit: u8) -> TestResult<Page> {
    let operation = info::CharacterInfoOperation::QuerySelf(
        info::PageRequest::new(offset, limit).ok_or("step query: invalid page")?,
    );
    let custody = StableCustody::begin(client);
    let reply = client
        .session_mut()
        .gated_command(
            info::CAPABILITY_CHARACTER_INFO_V1,
            info::COMMAND_TYPE_CHARACTER_INFO,
            &encode(operation),
        )
        .await?;
    custody.verify(client, "self query")?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("step query-self: observed status={:?} payload={:?}; need accepted Character Info reply", reply.status, reply.payload).into());
    }
    decode_page(&reply.payload, limit)
}

pub(super) fn visible_inventory(
    client: &DevClientSession,
) -> TestResult<Vec<(String, u16, u32, u32, u32)>> {
    let inventory = client
        .inventory()
        .ok_or("P12c missing visible carried state")?;
    let mut items = Vec::new();
    let mut add = |slot: String, entry: &oteryn_protocol_oteryn::item_view::ItemEntry| {
        items.push((
            slot,
            entry.appearance_id,
            entry.item_definition_ref.get(),
            entry.count.get(),
            entry.sub_type,
        ));
    };
    if let Some(backpack) = &inventory.main_backpack {
        add("backpack".into(), backpack);
    }
    for entry in &inventory.equipment {
        add(format!("{:?}", entry.slot), &entry.item);
    }
    for entry in &inventory.entries {
        add("carried".into(), entry);
    }
    items.sort_unstable();
    Ok(items)
}

pub(super) async fn logout(client: &mut DevClientSession, url: &str) -> TestResult {
    logout_with_capacity(client, url, None).await
}

pub(super) async fn logout_with_capacity(
    client: &mut DevClientSession,
    url: &str,
    fixture_capacity: Option<(u64, u64)>,
) -> TestResult {
    let custody = StableCustody::begin(client);
    let mut capacity = custody.capacity_assertions()?;
    let mut change = fixture_capacity
        .map(|(total, carried)| {
            harness_support::CapacityAssertions::expect_committed(
                client.last_server_sequence(),
                total,
                carried,
            )
        })
        .transpose()?;
    let deadline = tokio::time::Instant::now()
        + Duration::from_millis(oteryn_gameplay_combat_rules::pvp::KILL_BLOCK_MS);
    while client
        .session_mut()
        .combat_state()
        .ok_or("missing combat state before logout")?
        .in_fight
    {
        verdict::Harness::global().bounded_wait(deadline, "open-pvp-logout-lock");
        if tokio::time::Instant::now() >= deadline {
            return Err("Open PvP combat lock did not clear before logout".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        custody.drain_with_capacity(
            client,
            "combat lock wait",
            false,
            &mut capacity,
            &mut change,
        )?;
    }
    harness_support::asserted_logout(client, url).await?;
    custody.drain_with_capacity(client, "logout", false, &mut capacity, &mut change)?;
    Ok(())
}

fn one_pve_death(before: Page, after: Page) -> bool {
    after.deaths == before.deaths.saturating_add(1) && after.pvp_kills == before.pvp_kills
}

struct OpenWorld {
    url: String,
    address: std::net::SocketAddr,
    accounts: [String; 2],
    characters: [[u8; 16]; 2],
    world: [u8; 16],
    channel: [u8; 16],
    scope_generation: u64,
}

impl OpenWorld {
    async fn read() -> TestResult<Self> {
        use sqlx::Connection as _;
        let url = required("NODE_BOOT_PVP_DATABASE_URL")?;
        let address = required("NODE_BOOT_PVP_ADDRESS")?.parse()?;
        let accounts = [
            required("NODE_BOOT_PVP_ACCOUNT_ID")?,
            required("NODE_BOOT_PVP_SECOND_ACCOUNT_ID")?,
        ];
        let world = crate::node::uuid_bytes(&required("NODE_BOOT_PVP_WORLD_ID")?)
            .ok_or("invalid Open PvP World id")?;
        let channel = crate::node::uuid_bytes(&required("NODE_BOOT_PVP_CHANNEL_ID")?)
            .ok_or("invalid Open PvP Channel id")?;
        let mut db = sqlx::PgConnection::connect(&url).await?;
        let open: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_spell_field_world_policies WHERE world_id=encode($1,'hex')::uuid AND world_policy_revision='policy-s3b-1' AND world_type=2)",
        ).bind(world.as_slice()).fetch_one(&mut db).await?;
        if !open {
            return Err("bootstrapped PvP World does not have the Open PvP policy".into());
        }
        let scope: String = sqlx::query_scalar(
            "SELECT ownership_generation::text FROM game_runtime_scope_assignments WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid AND state=1",
        ).bind(world.as_slice()).bind(channel.as_slice()).fetch_one(&mut db).await?;
        let mut characters = [[0; 16]; 2];
        for (account, character) in accounts.iter().zip(&mut characters) {
            let found: Vec<Vec<u8>> = sqlx::query_scalar(
                "SELECT uuid_send(character_id) FROM game_character_roots WHERE account_id=$1::uuid AND world_id=encode($2,'hex')::uuid LIMIT 2",
            ).bind(account).bind(world.as_slice()).fetch_all(&mut db).await?;
            let [id] = found.as_slice() else {
                return Err("Open PvP Account needs exactly one bootstrapped character".into());
            };
            *character = id.as_slice().try_into()?;
        }
        db.close().await?;
        Ok(Self {
            url,
            address,
            accounts,
            characters,
            world,
            channel,
            scope_generation: scope.parse()?,
        })
    }
}

async fn prepare_pvp_player(
    clients: &SeamClients<'_>,
    profile: &'static str,
    tag: u8,
    index: usize,
    gold: Option<std::num::NonZeroU32>,
) -> TestResult<DevClientSession> {
    let mut player = connect_p12c_pvp(clients, tag, index).await?;
    let original_inventory = player
        .inventory()
        .ok_or("missing fixture entry inventory")?
        .clone();
    let session = player.join_snapshot().game_session_id;
    let socket = required("NODE_BOOT_PVP_CONTROL_SOCKET")?;
    let id = uuid_text(session.as_bytes());
    let output = tokio::task::spawn_blocking(move || {
        crate::qualification::provision_python()
            .arg(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../tools/qualification/node_boot/provision.py"),
            )
            .args(["--socket", &socket, "--session", &id, "--profile", profile])
            .output()
    })
    .await??;
    if !output.status.success() {
        return Err(format!(
            "P12c fixture profile {profile} refused: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    evidence(&format!(
        "P12C_FIXTURE mode=seeded profile={profile} level=8 reason=ordinary-leveling-exceeds-row-budget"
    ));
    if let Some(item) = gold {
        full_row_p05::wait_for_inventory(&mut player, "p12c-await-fixture-gold", |player| {
            player.inventory().is_some_and(|current| {
                inventory_adds_exact_stack(&original_inventory, current, item, 3)
            })
        })
        .await?;
        evidence("P12C_FIXTURE role=attacker platinum=3 gold_value=300 purpose=npc_purchase");
    }
    let character = clients.characters[index];
    let committed = client_row_p12c::committed_inventory(clients.url, character).await?;
    let (cap, weight, _) = &committed;
    if *cap != 67_000 {
        return Err(format!("P12c fixture {profile} committed capacity {cap}").into());
    }
    evidence(&format!(
        "P12C_FIXTURE profile={profile} capacity={cap} carried={weight}"
    ));
    logout_with_capacity(&mut player, clients.url, Some((*cap, *weight))).await?;
    let mut player = connect_p12c_pvp(clients, tag, index).await?;
    if player.join_snapshot().game_session_id == session {
        return Err("P12c seeded player admission reused its session".into());
    }
    if client_row_p12c::committed_inventory(clients.url, character).await? != committed {
        return Err(format!("P12c fixture {profile} changed on fresh admission").into());
    }
    if let Some(item) = gold
        && !player.inventory().is_some_and(|inventory| {
            inventory
                .entries
                .iter()
                .filter(|entry| entry.item_definition_ref == item)
                .map(|entry| u64::from(entry.count.get()))
                .sum::<u64>()
                == 3
        })
    {
        return Err("P12c fixture gold did not persist exactly after relog".into());
    }
    let page = query(&mut player, 0, 50).await?;
    let vitals = player.actor_vitals().ok_or("missing seeded PvP vitals")?;
    if (
        page.level,
        page.experience,
        vitals.max_health,
        vitals.max_mana,
    ) != (8, 4_200, 185, 90)
        || (page.deaths, page.pvp_kills) != (0, 0)
    {
        return Err(format!(
            "Open PvP profile {profile} requires level-8 derived stats and empty history: page={page:?} vitals={vitals:?}"
        )
        .into());
    }
    Ok(player)
}

pub(super) fn inventory_adds_exact_stack(
    before: &oteryn_protocol_oteryn::item_view::CharacterInventory,
    after: &oteryn_protocol_oteryn::item_view::CharacterInventory,
    item: std::num::NonZeroU32,
    quantity: u32,
) -> bool {
    if before
        .entries
        .iter()
        .any(|entry| entry.item_definition_ref == item)
    {
        return false;
    }
    let mut restored = after.clone();
    let Some(index) = restored
        .entries
        .iter()
        .position(|entry| entry.item_definition_ref == item && entry.count.get() == quantity)
    else {
        return false;
    };
    restored.entries.remove(index);
    &restored == before
}

async fn buy_pvp_axe(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    axe: std::num::NonZeroU32,
    coins: [(std::num::NonZeroU32, u64); 3],
) -> TestResult {
    use oteryn_dev_client::client_runtime::npc_shop;
    use oteryn_protocol_oteryn::npc_service as npc;

    let entry = tile(client.world_spatial().actor_position)?;
    let sam = full_e2ef4::approach_sam(client, world, npcs, true).await?;
    if served_name(client, &sam.identity)? != "Sam" {
        return Err("P12c expected the exact Sam actor before purchase".into());
    }
    let greeting = tokio::time::timeout(
        Duration::from_secs(10),
        super::client_row_e01::talk(client, sam, "hi", None),
    )
    .await
    .map_err(|_| "P12c Sam greeting conversation timed out")??;
    if greeting.open.map(|(actor, _)| actor) != Some(sam) {
        return Err("P12c Sam did not open the conversation".into());
    }
    let result = npc_shop::talk(
        client.session_mut(),
        &npc::NpcTalkIntent {
            npc_actor: sam,
            text: "trade".into(),
        },
    )
    .await?;
    if result != npc::NpcIntentDisposition::Ok {
        return Err(format!("P12c Sam trade refused: {result:?}").into());
    }
    let session = client.session_mut();
    let details =
        session.is_selected(oteryn_protocol_oteryn::trade_details::CAPABILITY_TRADE_DETAILS_V1);
    let delta = tokio::time::timeout(
        Duration::from_secs(10),
        session.read_gated_delta(npc::STATE_DOMAIN_NPC_TRADE_WINDOW, 1),
    )
    .await
    .map_err(|_| "P12c Sam trade window timed out")??;
    let window = npc::decode_npc_trade_window_for(&delta.payload, details)
        .map_err(|error| format!("P12c Sam window: {error:?}"))?;
    let (owner, revision) = window.open.ok_or("P12c Sam did not open a trade window")?;
    if owner != sam {
        return Err("P12c trade window changed NPC identity".into());
    }
    let (index, offer) = window
        .offers
        .iter()
        .enumerate()
        .find(|(_, offer)| {
            offer.side == npc::NpcTradeSide::Buy && offer.item_definition_ref == axe.get()
        })
        .ok_or("P12c Sam did not quote Battle Axe")?;
    if (offer.unit_price, offer.count) != (235, 1) {
        return Err(format!("P12c Battle Axe quote: {offer:?}").into());
    }

    let (capacity, before_weight, _) =
        client_row_p12c::committed_inventory(clients.url, clients.characters[0]).await?;
    let custody = StableCustody::begin(client);
    let before = custody
        .inventory
        .as_ref()
        .ok_or("missing inventory before Sam BUY")?;
    let is_coin = |item| coins.iter().any(|(coin, _)| *coin == item);
    let gold_value = |inventory: &oteryn_protocol_oteryn::item_view::CharacterInventory| {
        inventory
            .entries
            .iter()
            .filter_map(|entry| {
                coins
                    .iter()
                    .find(|(coin, _)| *coin == entry.item_definition_ref)
                    .map(|(_, value)| value * u64::from(entry.count.get()))
            })
            .sum::<u64>()
    };
    let gold = gold_value(before);
    let expected_gold = gold
        .checked_sub(u64::from(offer.unit_price))
        .ok_or("P12c has insufficient qualification gold")?;
    if before
        .entries
        .iter()
        .any(|entry| entry.item_definition_ref == axe)
    {
        return Err("P12c attacker already carries the Battle Axe".into());
    }
    let mut before_goods = before.clone();
    before_goods
        .entries
        .retain(|entry| !is_coin(entry.item_definition_ref));
    let purchase_sequence = client.last_server_sequence();
    let result = npc_shop::buy(
        client.session_mut(),
        &npc::NpcTradeIntent {
            npc_actor: sam,
            catalogue_revision: revision,
            offer_index: u32::try_from(index)?,
            side: offer.side,
            quantity: 1,
            expected_unit_price: offer.unit_price,
        },
    )
    .await?;
    if result != npc::NpcIntentDisposition::Ok {
        return Err(format!("P12c Sam BUY refused: {result:?}").into());
    }
    let (after_capacity, after_weight, _) =
        client_row_p12c::committed_inventory(clients.url, clients.characters[0]).await?;
    if after_capacity != capacity || after_weight == before_weight {
        return Err("P12c purchase did not commit its expected carried weight change".into());
    }
    let mut capacity = custody.capacity_assertions()?;
    let mut change = Some(harness_support::CapacityAssertions::expect_committed(
        purchase_sequence,
        after_capacity,
        after_weight,
    )?);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    let mut purchased = false;

    loop {
        for event in client.take_events() {
            let expected = change.is_some();
            if capacity.observe_event(&event, &mut change)? {
                if !expected {
                    return Err("P12c purchase published duplicate capacity".into());
                }
                continue;
            }
            match event {
                SessionEvent::Inventory(delta) => {
                    let mut goods = delta.value;
                    if purchased || gold_value(&goods) != expected_gold {
                        return Err(
                            "P12c Sam BUY published another inventory frame or the wrong debit"
                                .into(),
                        );
                    }
                    goods
                        .entries
                        .retain(|entry| !is_coin(entry.item_definition_ref));
                    if !inventory_adds_exact_stack(&before_goods, &goods, axe, 1) {
                        return Err(
                            "P12c Sam BUY changed custody beyond one Battle Axe and its coins"
                                .into(),
                        );
                    }
                    purchased = true;
                }
                SessionEvent::OpenContainer(_) | SessionEvent::ContainerViews(_) => {
                    return Err("P12c Sam BUY published collateral container changes".into());
                }
                _ => {}
            }
        }
        if !client.take_duplicate_outcomes().is_empty() {
            return Err("P12c Sam BUY published duplicate command outcomes".into());
        }
        if purchased && change.is_none() {
            capacity.check_snapshot(harness_support::CapacityCheckpoint::read(client))?;
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("P12c Sam BUY did not publish the purchased axe".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    evidence(&format!(
        "P12C_PURCHASE npc={sam:?} item=3266 count=1 debit={} gold={gold}->{expected_gold}",
        offer.unit_price
    ));
    let back = route(
        world,
        tile(client.world_spatial().actor_position)?,
        |cell| cell == entry,
    )
    .ok_or("P12c found no walking route back from Sam")?;
    walk_first_attempt(client, world, &back).await
}

async fn equip_pvp_axe(client: &mut DevClientSession, item: std::num::NonZeroU32) -> TestResult {
    use oteryn_dev_client::client_runtime::inventory::MoveRequest;
    use oteryn_protocol_oteryn::item_view::{EquipmentSlot, ItemMoveDestination, ItemMoveOutcome};
    // Battle Axe claims both hands. A direct item move only swaps the target slot.
    stow_equipment(client, |slot| slot == EquipmentSlot::LeftHand).await?;
    let inventory = client.inventory().ok_or("missing attacker inventory")?;
    let mut copies = inventory
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref == item);
    let axe = copies
        .next()
        .ok_or("P12c purchased axe missing after relog")?;
    if axe.count.get() != 1 || copies.next().is_some() {
        return Err("P12c purchase did not persist exactly one axe after relog".into());
    }
    let axe = *axe;
    let reply = client
        .session_mut()
        .move_item_counted(MoveRequest {
            source: axe.handle,
            destination: ItemMoveDestination::Equipment(EquipmentSlot::RightHand),
            count: None,
        })
        .await?;
    if reply.outcome != ItemMoveOutcome::Moved {
        return Err(format!("PvP axe equip refused: {reply:?}").into());
    }
    full_row_p05::wait_for_inventory(client, "p12c-equip-axe", |client| {
        client.inventory().is_some_and(|inventory| {
            inventory
                .equipment
                .iter()
                .any(|entry| entry.slot == EquipmentSlot::RightHand && entry.item == axe)
        })
    })
    .await
}

pub(super) async fn stow_combat_equipment(client: &mut DevClientSession) -> TestResult {
    stow_equipment(client, |_| true).await
}

async fn stow_equipment(
    client: &mut DevClientSession,
    selected: impl Fn(oteryn_protocol_oteryn::item_view::EquipmentSlot) -> bool,
) -> TestResult {
    use oteryn_dev_client::client_runtime::inventory::MoveRequest;
    use oteryn_dev_client::{ItemMoveDestination, ItemMoveOutcome};
    let inventory = client
        .inventory()
        .ok_or("missing combat participant inventory")?;
    let backpack = inventory.main_backpack;
    let equipment = inventory.equipment.clone();
    let mut expected_equipment = equipment.clone();
    let mut expected = full_row_w19a::quantities(client)?;
    let open = client.open_container().cloned();
    let views = client.session_mut().container_views().cloned();
    for entry in equipment.into_iter().filter(|entry| selected(entry.slot)) {
        *expected
            .entry(entry.item.item_definition_ref.get())
            .or_default() += u64::from(entry.item.count.get());
        expected_equipment.retain(|equipped| equipped.slot != entry.slot);
        let reply = client
            .session_mut()
            .move_item_counted(MoveRequest {
                source: entry.item.handle,
                destination: ItemMoveDestination::MainBackpack,
                count: None,
            })
            .await?;
        if reply.outcome != ItemMoveOutcome::Moved {
            return Err(format!(
                "P12c combat participant could not stow {:?}: {reply:?}",
                entry.slot
            )
            .into());
        }
        full_row_p05::wait_for_inventory(client, "p12c-stowed-combat-equipment", |client| {
            client.inventory().is_some_and(|inventory| {
                inventory.main_backpack == backpack && inventory.equipment == expected_equipment
            }) && full_row_w19a::quantities(client).is_ok_and(|actual| actual == expected)
        })
        .await?;
        if client.open_container() != open.as_ref()
            || client.session_mut().container_views() != views.as_ref()
        {
            return Err("P12c stowing gear changed container views".into());
        }
        let duplicates = client.take_duplicate_outcomes();
        if !duplicates.is_empty() {
            return Err(format!("P12c stow received duplicate outcomes {duplicates:?}").into());
        }
    }
    Ok(())
}

use oteryn_dev_client::client_ui::cyclopedia_character as panel;
use oteryn_protocol_oteryn::cyclopedia_character as history;

async fn cyclopedia_rows(
    client: &mut DevClientSession,
    tab: history::CharacterTab,
    offset: u16,
    limit: u8,
) -> TestResult<Vec<panel::HistoryRow>> {
    let capabilities = client.selected_capabilities();
    if !capabilities.contains(&history::CAPABILITY_CYCLOPEDIA_DEATH_DETAILS_V1) {
        return Err("P12c missing structured Cyclopedia death capability".into());
    }
    let mut view = panel::CyclopediaCharacterPanel {
        selected: true,
        tab,
        offset,
        limit,
        extensions: panel::TabExtensions {
            death_details: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let request = panel::request(&mut view, panel::Intent::Tab)
        .ok_or("P12c Cyclopedia panel could not send history request")?;
    let custody = StableCustody::begin(client);
    let reply = client
        .session_mut()
        .gated_command(request.capability, request.kind, &request.payload)
        .await?;
    custody.verify(client, "Cyclopedia query")?;
    if reply.status != CommandStatus::Accepted || !panel::apply_result(&mut view, &reply) {
        return Err(format!("P12c Cyclopedia tab {tab:?} offset {offset}: {reply:?}").into());
    }
    Ok(panel::history_rows(&view).into_iter().cloned().collect())
}

pub(super) async fn verify_encounter_death(
    client: &mut DevClientSession,
    at: i64,
    level: u32,
) -> TestResult {
    require_death(
        &cyclopedia_rows(client, history::CharacterTab::RecentDeaths, 0, 1).await?,
        at,
        level,
        ENCOUNTER_CREATURE_NAME,
        false,
    )
}

pub(super) async fn verify_death_history(
    client: &mut DevClientSession,
    newest_first: &[i64; 3],
) -> TestResult {
    let tab = history::CharacterTab::RecentDeaths;
    require_death_history(&cyclopedia_rows(client, tab, 0, 50).await?, newest_first)?;
    // The Character Info summary carries counts only. Check the populated offset
    // against the distinct timestamp exposed by the structured history command.
    require_death_history(
        &cyclopedia_rows(client, tab, 1, 1).await?,
        &newest_first[1..2],
    )
}

fn require_death_history(rows: &[panel::HistoryRow], newest_first: &[i64]) -> TestResult {
    if rows.len() != newest_first.len() {
        return Err(format!(
            "P12c expected {} deaths, received {}",
            newest_first.len(),
            rows.len()
        )
        .into());
    }
    for (row, &at) in rows.iter().zip(newest_first) {
        if row.status.is_some() {
            return Err("P12c death carries an unexpected PvP status".into());
        }
        require_death(
            std::slice::from_ref(row),
            at,
            1,
            ENCOUNTER_CREATURE_NAME,
            false,
        )?;
    }
    Ok(())
}

pub(super) async fn expected_home_temple(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    character: [u8; 16],
) -> TestResult<TilePos> {
    let towns = &world.base().subareas;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let home: Option<i32> = sqlx::query_scalar(
        "SELECT town_id FROM game_character_home_towns WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_optional(&mut db)
    .await?;
    let town = home
        .map(u32::try_from)
        .transpose()?
        .or(towns.default_town)
        .ok_or("P12c missing configured hometown")?;
    let temple = towns
        .town(town)
        .and_then(|town| town.temple)
        .ok_or("P12c configured hometown has no pinned temple")?;
    let expected = TilePos {
        x: temple.x,
        y: temple.y,
        floor: temple.floor,
    };
    evidence(&format!(
        "P12C_HOME_TEMPLE town={town} expected={expected:?}"
    ));
    Ok(expected)
}

pub(super) async fn death_timestamp(
    clients: &SeamClients<'_>,
    character: [u8; 16],
) -> TestResult<i64> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let at = sqlx::query_scalar(
        "SELECT committed_at FROM game_character_death_receipts
         WHERE character_id=encode($1,'hex')::uuid ORDER BY committed_at DESC LIMIT 1",
    )
    .bind(character.as_slice())
    .fetch_one(&mut db)
    .await?;
    Ok(at)
}

async fn kill_timestamp(clients: &SeamClients<'_>) -> TestResult<i64> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let at = sqlx::query_scalar(
        "SELECT floor(extract(epoch FROM committed_at)*1000)::bigint
         FROM game_character_unjustified_points WHERE character_id=encode($1,'hex')::uuid
         AND victim_character_id=encode($2,'hex')::uuid ORDER BY committed_at DESC LIMIT 1",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.characters[1].as_slice())
    .fetch_one(&mut db)
    .await?;
    Ok(at)
}

async fn pvp_damage_receipts(
    clients: &SeamClients<'_>,
    session: &[u8; 16],
    command_id: u64,
) -> TestResult<Vec<(u32, i64)>> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let harm: Vec<(i32, i64)> = sqlx::query_as(
        "SELECT damage, (extract(epoch FROM created_at) * 1000000)::bigint
         FROM game_character_pvp_harm
         WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric
           AND attacker=encode($3,'hex')::uuid AND victim=encode($4,'hex')::uuid AND damage > 0
         ORDER BY ordinal",
    )
    .bind(session.as_slice())
    .bind(command_id.to_string())
    .bind(clients.characters[0].as_slice())
    .bind(clients.characters[1].as_slice())
    .fetch_all(&mut db)
    .await?;
    harm.into_iter()
        .map(|(damage, at_us)| Ok((u32::try_from(damage)?, at_us)))
        .collect()
}

fn record_pvp_damage(
    event: SessionEvent,
    attacker: &oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
    observed: &mut Vec<(u32, u64)>,
) -> TestResult {
    use oteryn_protocol_oteryn::analyser::{AnalyserDamageSource, AnalyserFact};
    if let SessionEvent::AnalyserAttributedFacts(batch) = event {
        for fact in batch.value {
            match fact.fact {
                AnalyserFact::DamageInput {
                    value,
                    source: AnalyserDamageSource::Player,
                    ..
                } if fact.attacker.as_ref() == Some(attacker) => {
                    observed.push((value.get(), batch.server_sequence))
                }
                AnalyserFact::DamageInput { .. } | AnalyserFact::Dropped(_) => {
                    return Err(
                        format!("P12c victim got unexpected damage evidence {fact:?}").into(),
                    );
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn require_kill(rows: &[panel::HistoryRow], at: i64, victim: &str) -> TestResult {
    let expected = format!("{at}\tUnjustified\tKilled {victim}.");
    require_history_label(rows, &expected)
}

fn require_death(
    rows: &[panel::HistoryRow],
    at: i64,
    level: u32,
    killer: &str,
    pvp: bool,
) -> TestResult {
    let unjustified = if pvp { "Yes" } else { "No" };
    let expected = format!(
        "{at}\tDeath\t{level}\t{killer}\t{killer}\t{unjustified}\tDied at Level {level} by {killer}"
    );
    require_history_label(rows, &expected)
}

fn require_history_label(rows: &[panel::HistoryRow], expected: &str) -> TestResult {
    let [row] = rows else {
        return Err(format!(
            "P12c expected one Cyclopedia history row, found {}",
            rows.len()
        )
        .into());
    };
    let label = oteryn_dev_client::client_ui::cyclopedia_death_details::history_label(row);
    if label != expected {
        return Err(
            format!("P12c Cyclopedia history: expected {expected:?}, observed {label:?}").into(),
        );
    }
    evidence(&format!("P12C_CYCLOPEDIA {label:?}"));
    Ok(())
}

fn served_name(viewer: &DevClientSession, identity: &[u8; 16]) -> TestResult<String> {
    let name = viewer
        .world_entities()
        .and_then(|view| {
            view.iter()
                .find(|entry| &entry.entity.identity == identity)
                .and_then(|entry| entry.display_name)
        })
        .ok_or("P12c named player absent from the served world view")?;
    Ok(name
        .as_str()
        .map_err(|error| format!("P12c invalid served name: {error:?}"))?
        .to_owned())
}

pub(super) async fn complete_with_peer<T>(
    operation: impl std::future::Future<Output = TestResult<T>>,
    mut pump: impl AsyncFnMut() -> TestResult,
) -> TestResult<T> {
    let (done, mut completion) = tokio::sync::oneshot::channel();
    let operation = async {
        let result = operation.await;
        let _ = done.send(());
        result
    };
    let liveness = async {
        while matches!(
            completion.try_recv(),
            Err(tokio::sync::oneshot::error::TryRecvError::Empty)
        ) {
            // Finish each pump before checking completion. Cancellation after a
            // partial frame would leave the peer's TLS stream out of sync.
            pump().await?;
        }
        TestResult::Ok(())
    };
    let (result, liveness) = tokio::join!(operation, liveness);
    liveness?;
    result
}

async fn earn_pvp_kill(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
) -> TestResult<(DevClientSession, Vec<panel::HistoryRow>, Page)> {
    use oteryn_protocol_oteryn::{attack, pvp_expert};
    let index = provisioning::item_index()?;
    let axe = provisioning::item_reference(&index, 3266)?;
    let platinum = provisioning::item_reference(&index, 3035)?;
    let coins = [
        (provisioning::item_reference(&index, 3031)?, 1),
        (platinum, 100),
        (provisioning::item_reference(&index, 3043)?, 10_000),
    ];
    let mut attacker = prepare_pvp_player(clients, "s08-knight", 0xca, 0, Some(platinum)).await?;
    buy_pvp_axe(&mut attacker, clients, world, npcs, axe, coins).await?;
    logout(&mut attacker, clients.url).await?;
    drop(attacker);
    let mut victim = prepare_pvp_player(clients, "s08-sorcerer", 0xcd, 1, None).await?;
    if tile(victim.world_spatial().actor_position)? != TOWN {
        return Err("P12c victim fixture did not enter the temple".into());
    }
    let victim_temple = expected_home_temple(clients, world, clients.characters[1]).await?;
    stow_combat_equipment(&mut victim).await?;
    let unprotected = |at: TilePos| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| !tile.protection_zone())
    };
    let path = route(
        world,
        tile(victim.world_spatial().actor_position)?,
        unprotected,
    )
    .ok_or("no walkable Open PvP tile for the victim")?;
    walk_first_attempt(&mut victim, world, &path).await?;
    let victim_tile = tile(victim.world_spatial().actor_position)?;
    let victim_identity = *victim
        .world_entities()
        .ok_or("victim visibility absent")?
        .own_identity();

    let moving = async {
        let mut attacker = connect_p12c_pvp(clients, 0xce, 0).await?;
        equip_pvp_axe(&mut attacker, axe).await?;
        evidence(&format!(
            "P12C_PVP_ROUTE stationary_victim={victim_identity:?} tile={victim_tile:?}"
        ));
        let path = route_avoiding(
            world,
            tile(attacker.world_spatial().actor_position)?,
            |at| {
                unprotected(at)
                    && at != victim_tile
                    && at.floor == victim_tile.floor
                    && at
                        .x
                        .abs_diff(victim_tile.x)
                        .max(at.y.abs_diff(victim_tile.y))
                        == 1
            },
            |at| at != victim_tile,
        )
        .ok_or("no walkable adjacent Open PvP tile for the attacker")?;
        walk_first_attempt(&mut attacker, world, &path).await?;
        TestResult::Ok(attacker)
    };
    let victim_travel = StableCustody::begin(&mut victim);
    let mut attacker = complete_with_peer(moving, async || {
        victim.service_liveness(Duration::from_millis(100)).await?;
        victim_travel.verify(&mut victim, "victim during attacker travel")
    })
    .await?;
    let attacker_identity = *attacker
        .world_entities()
        .ok_or("P12c attacker visibility absent")?
        .own_identity();
    let attacker_name = served_name(&victim, &attacker_identity)?;
    let attacker_ref = victim
        .world_entities()
        .and_then(|view| {
            view.iter()
                .find(|entry| entry.entity.identity == attacker_identity)
                .map(|entry| entry.entity)
        })
        .ok_or("P12c attacker missing from victim visibility")?;
    let victim_name = served_name(&attacker, &victim_identity)?;
    for (player, tab) in [
        (&mut attacker, history::CharacterTab::RecentPvpKills),
        (&mut victim, history::CharacterTab::RecentDeaths),
    ] {
        if !cyclopedia_rows(player, tab, 0, 1).await?.is_empty() {
            return Err(format!("P12c pre-fight Cyclopedia {tab:?} was not empty").into());
        }
    }
    let before = query(&mut attacker, 0, 50).await?;
    let before_victim = query(&mut victim, 0, 50).await?;
    let modes = pvp_expert::ExpertFightModes {
        expert: pvp_expert::ExpertMode::RedFist,
        modes: attack::FightModes {
            fight_mode: attack::FightMode::Offensive,
            secure: false,
            ..attack::FightModes::DEFAULT
        },
    };
    let reply = attacker
        .session_mut()
        .gated_command(
            pvp_expert::CAPABILITY_PVP_EXPERT_V1,
            pvp_expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT,
            &pvp_expert::encode_expert_fight_modes(&modes),
        )
        .await?;
    if reply.status != CommandStatus::Accepted
        || attack::decode_attack_intent_result(&reply.payload)
            != Ok(attack::AttackIntentDisposition::Ok)
    {
        return Err(format!("Open PvP aggressive modes refused: {reply:?}").into());
    }
    let admission = attacker.join_snapshot().game_session_id;
    let attacker_custody = StableCustody::begin(&mut attacker);
    let victim_custody = StableCustody::begin(&mut victim);
    let expiry = complete_with_peer(
        async {
            let mut db = sqlx::PgConnection::connect(clients.url).await?;
            // Use the same durable decision and PostgreSQL clock as PvP legality.
            let expiry: i64 = sqlx::query_scalar(
                "SELECT r.authorization_decided_at + 10
                 FROM game_durability_reconnect_sessions s
                 JOIN game_durability_fresh_admission_receipts r
                   ON r.replay_key = COALESCE(s.fresh_replay_key, s.initial_fresh_replay_key)
                 CROSS JOIN LATERAL pg_sleep(GREATEST(0, r.authorization_decided_at + 10
                      - extract(epoch FROM clock_timestamp()))::double precision)
                 WHERE s.game_session_id = encode($1, 'hex')::uuid",
            )
            .bind(admission.as_bytes().as_slice())
            .fetch_one(&mut db)
            .await?;
            Ok(expiry)
        },
        async || {
            attacker
                .service_liveness(Duration::from_millis(100))
                .await?;
            victim.service_liveness(Duration::from_millis(100)).await?;
            attacker_custody.verify(&mut attacker, "attacker login protection")?;
            victim_custody.verify(&mut victim, "victim login protection")
        },
    )
    .await?;
    evidence(&format!(
        "P12C_PVP_PROTECTION session={admission:?} expiry_unix_s={expiry}"
    ));
    let target = attacker
        .world_entities()
        .and_then(|view| {
            view.iter()
                .find(|entry| entry.entity.identity == victim_identity)
        })
        .ok_or("victim missing from attacker visibility")?
        .entity;
    let initial_health = victim
        .actor_vitals()
        .ok_or("missing pre-fight victim vitals")?
        .health;
    let mut lowest_health = initial_health;
    let mut damage_frames = Vec::new();
    let attack = attacker.session_mut().attack_target(Some(&target)).await?;
    if attack.disposition != attack::AttackIntentDisposition::Ok {
        return Err(format!("Open PvP attack refused: {attack:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(150);
    verdict::Harness::global().bounded_wait(deadline, "open-pvp-kill-credit");
    loop {
        attacker
            .service_liveness(Duration::from_millis(250))
            .await?;
        victim.service_liveness(Duration::from_millis(100)).await?;
        attacker_custody.drain(&mut attacker, "PvP attacker", true)?;
        for event in victim_custody.drain(&mut victim, "PvP victim", true)? {
            if let SessionEvent::ActorVitals(delta) = &event {
                lowest_health = lowest_health.min(delta.value.health);
            }
            record_pvp_damage(event, &attacker_ref, &mut damage_frames)?;
        }
        if lowest_health == 0
            && victim_tile != victim_temple
            && tile(victim.world_spatial().actor_position)? == victim_temple
            && victim
                .actor_vitals()
                .is_some_and(|vitals| vitals.health == vitals.max_health)
        {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("no live PvP respawn before deadline; victim-health={initial_health}->{lowest_health} victim-position={:?}", victim.world_spatial().actor_position).into());
        }
    }
    let harm = pvp_damage_receipts(clients, admission.as_bytes(), attack.command_id).await?;
    let damage_deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    while damage_frames.len() < harm.len() && tokio::time::Instant::now() < damage_deadline {
        attacker.service_liveness(Duration::from_millis(50)).await?;
        attacker_custody.drain(&mut attacker, "PvP attacker damage publication", true)?;
        victim.service_liveness(Duration::from_millis(50)).await?;
        for event in victim_custody.drain(&mut victim, "PvP victim damage publication", true)? {
            record_pvp_damage(event, &attacker_ref, &mut damage_frames)?;
        }
    }
    if harm.is_empty() || damage_frames.len() != harm.len() {
        return Err(
            format!("P12c damage differs: wire={damage_frames:?} committed={harm:?}").into(),
        );
    }
    use harness_support::{DamageKey, DamageValue, ServerDamageEvidence, server_damage_oracle};
    for ((observed, server_sequence), (damage, at_us)) in damage_frames.into_iter().zip(harm) {
        let key = DamageKey {
            target,
            command_id: attack.command_id,
            server_sequence,
        };
        server_damage_oracle(
            key,
            DamageValue::Hit(u64::from(observed)),
            &[ServerDamageEvidence {
                key,
                value: DamageValue::Hit(u64::from(damage)),
            }],
        )?;
        evidence(&format!(
            "P12C_PVP_DAMAGE command_id={} server_sequence={server_sequence} server_unix_us={at_us} damage={damage}",
            attack.command_id,
        ));
    }
    let after = query(&mut attacker, 0, 50).await?;
    let victim_page = query(&mut victim, 0, 50).await?;
    if after.pvp_kills != before.pvp_kills + 1 || victim_page.deaths != before_victim.deaths + 1 {
        return Err(format!("PvP respawn lacked exact history credit; killer-history={}->{} victim-deaths={}->{} victim-health={initial_health}->{lowest_health}", before.pvp_kills, after.pvp_kills, before_victim.deaths, victim_page.deaths).into());
    }
    let kill_at = kill_timestamp(clients).await?;
    let victim_death_at = death_timestamp(clients, clients.characters[1]).await?;
    let kills = cyclopedia_rows(&mut attacker, history::CharacterTab::RecentPvpKills, 0, 1).await?;
    require_kill(&kills, kill_at, &victim_name)?;
    if !cyclopedia_rows(&mut attacker, history::CharacterTab::RecentPvpKills, 1, 1)
        .await?
        .is_empty()
    {
        return Err("P12c Cyclopedia offset one repeated the only kill".into());
    }
    let victim_history =
        cyclopedia_rows(&mut victim, history::CharacterTab::RecentDeaths, 0, 1).await?;
    require_death(&victim_history, victim_death_at, 8, &attacker_name, true)?;
    let cancel = attacker.session_mut().attack_target(None).await?;
    if cancel.disposition != attack::AttackIntentDisposition::Ok {
        return Err(format!("P12c attacker could not clear its target: {cancel:?}").into());
    }
    let victim_session = victim.join_snapshot().game_session_id;
    let victim_id = clients.characters[1];
    let committed_victim = client_row_p12c::committed_inventory(clients.url, victim_id).await?;
    let visible_victim = visible_inventory(&victim)?;
    let releasing = async {
        logout(&mut victim, clients.url).await?;
        let mut db = sqlx::PgConnection::connect(clients.url).await?;
        let saved: (i32, i32, i16) = sqlx::query_as(
            "SELECT tile_x, tile_y, tile_floor FROM game_character_last_positions
             WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
        )
        .bind(victim_id.as_slice())
        .bind(clients.world.as_slice())
        .fetch_one(&mut db)
        .await?;
        let expected = (
            i32::from(victim_temple.x),
            i32::from(victim_temple.y),
            -i16::from(victim_temple.floor),
        );
        if saved != expected {
            return Err(format!(
                "P12c victim logout saved {saved:?}, expected temple {expected:?}"
            )
            .into());
        }
        let mut fresh = connect_p12c_pvp(clients, 0xcc, 1).await?;
        if fresh.join_snapshot().game_session_id == victim_session {
            return Err("P12c victim re-admission reused its GameSession".into());
        }
        if tile(fresh.world_spatial().actor_position)? != victim_temple {
            return Err("P12c victim relog did not retain the hometown temple position".into());
        }
        if client_row_p12c::committed_inventory(clients.url, victim_id).await? != committed_victim
            || visible_inventory(&fresh)? != visible_victim
        {
            return Err("P12c victim carried state changed after relog".into());
        }
        let durable = query(&mut fresh, 0, 50).await?;
        if durable != victim_page {
            return Err(format!("P12c victim death history changed after relog: before={victim_page:?} after={durable:?}").into());
        }
        require_death(
            &cyclopedia_rows(&mut fresh, history::CharacterTab::RecentDeaths, 0, 1).await?,
            victim_death_at,
            8,
            &attacker_name,
            true,
        )?;
        TestResult::Ok((fresh, durable))
    };
    let (mut fresh, durable) = complete_with_peer(releasing, async || {
        attacker
            .service_liveness(Duration::from_millis(100))
            .await?;
        attacker_custody.drain(&mut attacker, "attacker during victim relog", true)?;
        Ok(())
    })
    .await?;
    let visible = info::CharacterInfoOperation::QueryVisible {
        character: clients.characters[1],
        page: info::PageRequest::new(0, 1).ok_or("P12c foreign page")?,
    };
    let refused = client_row_p12c::send(&mut attacker, visible).await?;
    if refused.status != CommandStatus::Rejected
        || refused.payload != [info::CharacterInfoRefusal::AuthorizationDenied as u8]
    {
        return Err(format!("P12c foreign target before consent: {refused:?}").into());
    }
    client_row_p12c::authorize_foreign(
        &mut attacker,
        &mut fresh,
        clients.url,
        [clients.characters[0], clients.characters[1]],
    )
    .await?;
    let allowed = client_row_p12c::send(&mut attacker, visible).await?;
    if allowed.status != CommandStatus::Accepted || decode_page(&allowed.payload, 1)? != durable {
        return Err(format!("P12c same foreign target after consent: {allowed:?}").into());
    }
    logout(&mut fresh, clients.url).await?;
    Ok((attacker, kills, durable))
}

pub(super) async fn walk_first_attempt(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    let custody = StableCustody::begin(client);
    for &direction in path {
        let from = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, from, direction).ok_or("P12c route has no landing")?;
        let outcome = client.step(direction).await.map_err(|error| {
            evidence(&format!(
                "P12C_MOVEMENT_FAILURE from={from:?} expected={expected:?} direction={direction:?} error={error}"
            ));
            error
        })?;
        let actual = tile(client.world_spatial().actor_position)?;
        if harness_support::route_step(&outcome, actual == expected).is_err() {
            let occupants = client.world_entities().into_iter().flat_map(|view| {
                view.iter()
                    .filter(move |entry| {
                        &entry.entity.identity != view.own_identity()
                            && tile(entry.position).ok() == Some(expected)
                    })
                    .map(|entry| entry.entity)
            });
            let occupant = harness_support::route_occupant(actual == from, occupants);
            evidence(&format!(
                "P12C_ROUTE_REFUSAL command_id={} server_sequence={} from={from:?} expected={expected:?} occupant={occupant:?} disposition={:?}",
                outcome.command_id, outcome.result_server_sequence, outcome.disposition
            ));
            return Err(format!(
                "P12c route step from={from:?} expected={expected:?} actual={actual:?} occupant={occupant:?} outcome={outcome:?}"
            ).into());
        }
        verdict::Harness::global().progress("walk");
        custody.verify(client, "walk step")?;
        if outcome.step_wait_ms != 0 {
            client
                .service_liveness(Duration::from_millis(u64::from(outcome.step_wait_ms)))
                .await?;
            custody.verify(client, "walk cadence wait")?;
        }
    }
    Ok(())
}

fn validate_kill_pages(first: Page, offset_one: Page) -> TestResult {
    // The Global experience table starts level eight at 4,200 XP.
    if (first.level, first.experience, first.deaths, first.pvp_kills) != (8, 4_200, 0, 1) {
        return Err(format!(
            "P12c post-fight summary: expected level 8, no deaths and one kill; observed {first:?}"
        )
        .into());
    }
    let expected = Page {
        pvp_kills: 0,
        ..first
    };
    if offset_one != expected {
        return Err(
            format!("P12c offset one: expected {expected:?}, observed {offset_one:?}").into(),
        );
    }
    Ok(())
}

const ENCOUNTER_CREATURE_KEY: &str = "oteryn:creature.cyclops";
const ENCOUNTER_CREATURE_NAME: &str = "Cyclops";

pub(super) const ENCOUNTER_CLEARING: TilePos = TilePos {
    x: 32369,
    y: 32230,
    floor: -7,
};

pub(super) async fn place_encounter_creature(
    client: &mut DevClientSession,
    world: &BundleWorld,
    socket_env: &str,
) -> TestResult<oteryn_dev_client::EntityRef> {
    let clearing = ENCOUNTER_CLEARING;
    if world
        .base()
        .tile(clearing.x, clearing.y, clearing.floor)
        .is_none_or(|cell| cell.protection_zone())
    {
        return Err("P12c placement clearing is unavailable".into());
    }
    let from = tile(client.world_spatial().actor_position)?;
    let path =
        route(world, from, |at| at == clearing).ok_or("P12c placement clearing is unreachable")?;
    full_row_p12c::walk_first_attempt(client, world, &path).await?;

    let scope = full_row_p12c::StableCustody::begin(client);
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let answer = request_fixture_control_at(
        socket_env,
        session,
        "--spawn",
        ENCOUNTER_CREATURE_KEY.to_owned(),
    )
    .await
    .map_err(|reason| format!("P12c Cyclops placement refused: {reason}"))?;
    let creature = parse_spawned_entity(&answer)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    verdict::Harness::global().bounded_wait(deadline, "observe-placed-cyclops");
    loop {
        let creatures = client
            .world_entities()
            .ok_or("P12c placement creature view missing")?;
        if creatures.iter().any(|actor| {
            actor.kind == oteryn_dev_client::EntityKind::Creature
                && actor.entity != creature
                && tile(actor.position).is_ok_and(|at| at.floor == clearing.floor)
        }) {
            return Err("P12c placement clearing contains another creature".into());
        }
        if let Some(actor) = creatures.get(&creature) {
            let position = tile(actor.position)?;
            if actor.kind != oteryn_dev_client::EntityKind::Creature
                || actor
                    .display_name
                    .as_ref()
                    .and_then(|name| name.as_str().ok())
                    != Some(ENCOUNTER_CREATURE_NAME)
                || position.floor != clearing.floor
                || position
                    .x
                    .abs_diff(clearing.x)
                    .max(position.y.abs_diff(clearing.y))
                    != 1
            {
                return Err(format!("P12c placed creature {creature:?} at {position:?}").into());
            }
            evidence(&format!(
                "P12C_FIXTURE kind=placement creature={ENCOUNTER_CREATURE_NAME} entity={creature:?} tile={position:?}"
            ));
            return Ok(creature);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("P12c placement did not publish the exact creature".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        scope.verify(client, "creature placement")?;
    }
}

async fn select_encounter_target(
    client: &mut DevClientSession,
    target: Option<&oteryn_dev_client::EntityRef>,
) -> TestResult {
    let outcome = client.session_mut().attack_target(target).await?;
    if outcome.disposition != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok {
        return Err(format!("P12c encounter target {target:?} refused: {outcome:?}").into());
    }
    Ok(())
}

fn creature_health_percent(
    client: &DevClientSession,
    target: &oteryn_dev_client::EntityRef,
) -> TestResult<u8> {
    use oteryn_protocol_oteryn::world_spatial_entities::EntityDetail;

    match client.world_entities().and_then(|view| view.get(target)) {
        Some(actor) => match actor.detail {
            EntityDetail::Actor { health_percent, .. }
            | EntityDetail::ActorWithIcons { health_percent, .. } => Ok(health_percent),
            _ => Err("P12c encounter target has no creature health".into()),
        },
        None => Err(format!("P12c encounter target {target:?} left visibility").into()),
    }
}

pub(super) async fn observe_temple_respawn(
    client: &mut DevClientSession,
    temple: TilePos,
    target: oteryn_dev_client::EntityRef,
    death_capacity: Option<(u64, u64)>,
) -> TestResult {
    let custody = StableCustody::begin(client);
    let mut capacity = custody.capacity_assertions()?;
    let mut change = death_capacity
        .map(|(total, carried)| {
            harness_support::CapacityAssertions::expect_committed(
                client.last_server_sequence(),
                total,
                carried,
            )
        })
        .transpose()?;
    let mut publication_deadline = None;
    let encounter = client.world_spatial().actor_position;
    if tile(encounter)? == temple {
        return Err("P12c lethal encounter started on the temple tile".into());
    }
    let health = client
        .actor_vitals()
        .filter(|vitals| vitals.health != 0)
        .ok_or("P12c encounter requires a living character")?
        .health;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    let mut engagement = Some(creature_health_percent(client, &target)?);
    select_encounter_target(client, Some(&target)).await?;

    let mut lethal_sequence = None;
    loop {
        client.service_liveness(Duration::from_millis(50)).await?;
        for event in custody.drain_with_capacity(
            client,
            "PvE combat and respawn",
            true,
            &mut capacity,
            &mut change,
        )? {
            if let SessionEvent::ActorVitals(delta) = &event
                && delta.value.health == 0
            {
                lethal_sequence = Some(delta.server_sequence);
            }
            if let Some(sequence) = custody.capacity.changed_sequence(&event)
                && lethal_sequence.is_none_or(|lethal| lethal >= sequence)
            {
                return Err("P12c capacity changed before the lethal publication".into());
            }
        }
        if let Some(starting_percent) = engagement
            && lethal_sequence.is_none()
        {
            let percent = creature_health_percent(client, &target)?;
            let current = client
                .actor_vitals()
                .ok_or("missing encounter vitals")?
                .health;
            if percent < starting_percent || current < health {
                select_encounter_target(client, None).await?;
                evidence(&format!(
                    "P12C_ENGAGEMENT entity={target:?} player_health={health}->{current} creature_percent={starting_percent}->{percent}"
                ));
                engagement = None;
            }
        }
        if let Some(sequence) = lethal_sequence
            && tile(client.world_spatial().actor_position)? == temple
            && client
                .actor_vitals()
                .is_some_and(|vitals| vitals.health == vitals.max_health)
        {
            if change.is_none() {
                evidence(&format!(
                    "P12C_RESPAWN lethal_sequence={sequence} temple={temple:?}"
                ));
                break;
            }
            let capacity_deadline = publication_deadline
                .get_or_insert_with(|| tokio::time::Instant::now() + Duration::from_secs(6));
            if tokio::time::Instant::now() >= *capacity_deadline {
                return Err("P12c death capacity publication missing".into());
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step 4 combat: timeout lethal_sequence={lethal_sequence:?} position={:?}; need lethal damage and respawn deltas", client.world_spatial().actor_position).into());
        }
    }
    Ok(())
}

async fn journey(core: &SeamClients<'_>) -> TestResult {
    let open = OpenWorld::read().await.map_err(|error| format!("step=open-pvp-admission need=bootstrapped-Open-PvP-World observed={error}; source:tools/qualification/node_boot/run.sh:1619"))?;
    let clients = &SeamClients {
        address: open.address,
        url: &open.url,
        accounts: &open.accounts,
        characters: &open.characters,
        world: open.world,
        channel: open.channel,
        scope_generation: open.scope_generation,
        runtime: None,
        ..*core
    };
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    // Both nodes serve this bundle. Reuse the core map for route planning and
    // keep every player connection scoped to the Open PvP node.
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&core.world)?,
        ChannelId::decode(&core.channel)?,
    )?;
    let (mut client, kills, victim_summary) = earn_pvp_kill(clients, world, &metadata.npcs).await.map_err(|error| {
        verdict::context(format!("step=pvp-kill-history need=credited-unjustified-Open-PvP-kill observed={error}; source:crates/gameplay/durability/src/durability/character_title.rs:309"), error)
    })?;
    let baseline = query(&mut client, 0, 50).await?;
    let paged = query(&mut client, 1, 1).await?;
    validate_kill_pages(baseline, paged)?;
    if !cyclopedia_rows(&mut client, history::CharacterTab::RecentDeaths, 0, 1)
        .await?
        .is_empty()
    {
        return Err("P12c pre-encounter Cyclopedia deaths were not empty".into());
    }

    let temple = expected_home_temple(clients, world, clients.characters[0]).await?;
    stow_combat_equipment(&mut client).await?;
    let creature =
        place_encounter_creature(&mut client, world, "NODE_BOOT_PVP_CONTROL_SOCKET").await?;
    let (_, carried_before_death, _) =
        client_row_p12c::committed_inventory(clients.url, clients.characters[0]).await?;
    observe_temple_respawn(
        &mut client,
        temple,
        creature,
        Some((65_000, carried_before_death)),
    )
    .await?;
    let (post_death_capacity, post_death_weight, _) =
        client_row_p12c::committed_inventory(clients.url, clients.characters[0]).await?;
    if (post_death_capacity, post_death_weight) != (65_000, carried_before_death) {
        return Err("P12c live death committed unexpected capacity or carried weight".into());
    }
    evidence(&format!(
        "P12C_CAPACITY action=live-death capacity={post_death_capacity} carried={post_death_weight}"
    ));
    let after = query(&mut client, 0, 50).await?;
    if after.level != 6 || !one_pve_death(baseline, after) {
        return Err(format!("step 4 history delta: before={baseline:?} after={after:?}; need one death and retained PvP kill").into());
    }
    let death_at = death_timestamp(clients, clients.characters[0]).await?;
    verify_encounter_death(&mut client, death_at, 8).await?;
    let old_session = client.join_snapshot().game_session_id;
    let (_, _, before_relog) =
        client_row_p12c::committed_inventory(clients.url, clients.characters[0]).await?;
    let before_visible = visible_inventory(&client)?;
    logout(&mut client, clients.url).await?;
    client = connect_p12c_pvp(clients, 0xcb, 0).await?;
    if client.join_snapshot().game_session_id == old_session {
        return Err("step 5 fresh admission: server reused GameSession".into());
    }
    let (_, _, after_relog) =
        client_row_p12c::committed_inventory(clients.url, clients.characters[0]).await?;
    if before_relog != after_relog || before_visible != visible_inventory(&client)? {
        return Err("P12c attacker carried instances changed on relog".into());
    }
    let durable = query(&mut client, 0, 50).await?;
    if durable != after {
        return Err(format!("step 5 durable recheck: before-logout={after:?} fresh={durable:?}; need identical summary/history counts").into());
    }
    verify_encounter_death(&mut client, death_at, 8).await?;
    let durable_kills =
        cyclopedia_rows(&mut client, history::CharacterTab::RecentPvpKills, 0, 1).await?;
    if durable_kills != kills {
        return Err(format!(
            "P12c Cyclopedia PvP history changed after relog: {kills:?} -> {durable_kills:?}"
        )
        .into());
    }
    let visible = client_row_p12c::send(
        &mut client,
        info::CharacterInfoOperation::QueryVisible {
            character: clients.characters[1],
            page: info::PageRequest::new(0, 1).ok_or("P12c foreign page after attacker relog")?,
        },
    )
    .await?;
    if visible.status != CommandStatus::Accepted
        || decode_page(&visible.payload, 1)? != victim_summary
    {
        return Err(
            format!("P12c foreign summary changed after attacker relog: {visible:?}").into(),
        );
    }
    client_row_p12c::verify_committed_consent(
        clients.url,
        clients.characters[0],
        clients.characters[1],
    )
    .await?;
    logout(&mut client, clients.url).await?;
    if durable.pvp_kills == 0 {
        return Err("step=pvp-kill-history observed=0 need=credited-unjustified-Open-PvP-kill-on-this-character; source:crates/gameplay/durability/src/durability/character_title.rs:309".into());
    }
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>, own_client_replay: bool) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(
        Duration::from_secs(1800),
        verdict::observe(async {
            journey(clients).await?;
            if own_client_replay {
                client_row_p12c::journey(clients).await?;
            }
            TestResult::Ok(())
        }),
    )
    .await;
    let failure = match result {
        Ok(Ok(())) => None,
        Ok(Err(error)) => Some(error.to_string()),
        Err(_) => Some("step=character-history-journey observed=1800s-timeout".into()),
    };
    if let Some(error) = &failure {
        evidence(&format!("P12C_GAP {error}"));
    }
    evidence(&format!(
        "e2e_all scenario=P12c.full status={} seconds={:.3}",
        if failure.is_none() { "PASS" } else { "FAIL" },
        started.elapsed().as_secs_f64()
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_gold_requires_exactly_one_stack_and_no_collateral() -> TestResult {
        use oteryn_protocol_oteryn::item_view::{CharacterInventory, ItemEntry};
        let coin = std::num::NonZeroU32::new(19_875).ok_or("coin reference")?;
        let before = CharacterInventory::default();
        let mut after = before.clone();
        assert!(!inventory_adds_exact_stack(&before, &after, coin, 3));
        after.entries.push(ItemEntry {
            appearance_id: 3035,
            handle: std::num::NonZeroU64::MIN,
            item_definition_ref: coin,
            count: std::num::NonZeroU32::new(3).ok_or("platinum count")?,
            sub_type: 0,
        });
        assert!(inventory_adds_exact_stack(&before, &after, coin, 3));
        assert!(!inventory_adds_exact_stack(&after, &after, coin, 3));
        after.entries.push(after.entries[0]);
        assert!(!inventory_adds_exact_stack(&before, &after, coin, 3));
        after.entries.pop();
        after.main_backpack = Some(after.entries[0]);
        assert!(!inventory_adds_exact_stack(&before, &after, coin, 3));
        Ok(())
    }

    #[test]
    fn pve_history_can_advance_before_pvp_and_cannot_credit_a_frag() {
        let entry = Page {
            level: 8,
            experience: 4200,
            counters: [0; 6],
            deaths: 0,
            pvp_kills: 0,
        };
        let after = Page { deaths: 1, ..entry };
        assert!(one_pve_death(entry, after));
        assert!(!one_pve_death(
            entry,
            Page {
                pvp_kills: 1,
                ..after
            }
        ));
    }

    #[test]
    fn kill_pages_reject_repeated_first_page_and_zero_level() -> TestResult {
        let first = Page {
            level: 8,
            experience: 4200,
            counters: [0; 6],
            deaths: 0,
            pvp_kills: 1,
        };
        let second = Page {
            pvp_kills: 0,
            ..first
        };
        validate_kill_pages(first, second)?;
        assert!(validate_kill_pages(first, first).is_err());
        assert!(
            validate_kill_pages(Page { level: 0, ..first }, Page { level: 0, ..second }).is_err()
        );
        Ok(())
    }

    #[tokio::test]
    async fn completed_operation_finishes_in_flight_peer_frame() -> TestResult {
        let (started, in_flight) = tokio::sync::oneshot::channel();
        let (release, resume) = tokio::sync::oneshot::channel();
        let mut started = Some(started);
        let mut resume = Some(resume);
        let finished = std::cell::Cell::new(false);
        let op = async {
            in_flight.await?;
            release
                .send(())
                .map_err(|()| "peer frame was canceled before completion")?;
            Ok(())
        };
        complete_with_peer(op, async || {
            started
                .take()
                .ok_or("unexpected extra peer pump")?
                .send(())
                .map_err(|()| "operation stopped before the peer read")?;
            resume.take().ok_or("missing frame continuation")?.await?;
            finished.set(true);
            Ok(())
        })
        .await?;
        assert!(finished.get());
        Ok(())
    }

    #[test]
    fn cyclopedia_history_rejects_wrong_identity_time_and_cause() -> TestResult {
        let kill = panel::HistoryRow {
            at: 42,
            status: Some(history::KillStatus::Unjustified),
            description: "Killed Victim.".into(),
            death: None,
        };
        require_kill(std::slice::from_ref(&kill), 42, "Victim")?;
        assert!(require_kill(std::slice::from_ref(&kill), 42, "Other").is_err());
        assert!(require_kill(std::slice::from_ref(&kill), 41, "Victim").is_err());
        let mut death = panel::HistoryRow {
            at: 43,
            status: None,
            description: "Died at Level 8 by Poison Spider".into(),
            death: Some(history::DeathDetails {
                level: 8,
                killer: "Poison Spider".into(),
                most_damage: "Poison Spider".into(),
                unjustified: false,
            }),
        };
        require_death(std::slice::from_ref(&death), 43, 8, "Poison Spider", false)?;
        death.description = "Died at Level 8 by a rat".into();
        assert!(require_death(&[death], 43, 8, "Poison Spider", false).is_err());
        Ok(())
    }

    #[test]
    fn populated_death_offset_and_older_relog_rows_require_exact_identity() -> TestResult {
        let deaths = [31, 21, 11];
        let mut rows = deaths.map(|at| panel::HistoryRow {
            at,
            status: None,
            description: "Died at Level 1 by Cyclops".into(),
            death: Some(history::DeathDetails {
                level: 1,
                killer: "Cyclops".into(),
                most_damage: "Cyclops".into(),
                unjustified: false,
            }),
        });
        require_death_history(&rows, &deaths)?;
        require_death_history(&rows[1..2], &deaths[1..2])?;
        assert!(require_death_history(&rows[..1], &deaths[1..2]).is_err());
        rows[2]
            .death
            .as_mut()
            .ok_or("fixture death details")?
            .killer = "Rat".into();
        assert!(require_death_history(&rows, &deaths).is_err());
        Ok(())
    }

    #[test]
    fn page_decoder_is_bounded_and_strict() -> TestResult {
        let mut bytes = vec![0];
        bytes.extend_from_slice(&8i64.to_le_bytes());
        bytes.extend_from_slice(&4_200i64.to_le_bytes());
        for value in 1..=6i64 {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&[
            1,
            info::CharacterTitle::AdeptArmorer.id(),
            info::CharacterTitle::AdeptArmorer.id(),
        ]);
        let page = decode_page(&bytes, 1)?;
        assert_eq!(
            (page.level, page.experience, page.deaths, page.pvp_kills),
            (8, 4_200, 1, 1)
        );
        for end in 0..bytes.len() {
            assert!(decode_page(&bytes[..end], 1).is_err());
        }
        bytes.push(0);
        assert!(decode_page(&bytes, 1).is_err());
        Ok(())
    }
}
