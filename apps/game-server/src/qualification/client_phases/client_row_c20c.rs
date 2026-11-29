//! Capture the protection receipt from this batch's own Open PvP death.
use super::*;
use super::{client_row_p20, full_e2ef6};
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::container_tree::{
    ContainerView, ContainerViewIntent, ContainerViewOutcome,
};
use oteryn_protocol_oteryn::death_protection::{
    CAPABILITY_DEATH_PROTECTION_V1, COMMAND_TYPE_DEATH_PROTECTION_QUERY, DeathProtectionReply,
};
use oteryn_protocol_oteryn::item_view::{CharacterInventory, ItemEntry, ItemHandle};
use sha2::{Digest, Sha256};
use std::io::Write as _;
use std::num::NonZeroU32;

const ROW: &str = "C20c.client";
const SHIELDING: &str = "oteryn:blessing.the_spiritual_shielding";
// Global prices through level 30: https://www.tibiawiki.com.br/wiki/Blessings
// The same entry price applies to https://www.tibiawiki.com.br/wiki/Twist_of_Fate.
const BLESSING_PRICE: u64 = 2_000;
const CRYSTAL_GOLD: u64 = 10_000;
// Gorn sells Basket for 6 gp and Rope for 50 gp: https://www.tibiawiki.com.br/wiki/Gorn
const BASKET_PRICE: u64 = 6;
const ROPE_PRICE: u64 = 50;
const STARTER_SWORD: u32 = 3272;
const TWIST: &str = "oteryn:blessing.twist_of_fate";

// Advertise the live commands and projections this row exercises and the Channel's required
// map capabilities. Optional panels outside this journey add baseline owner work at each join.
const CAPABILITIES: &[u32] = &[
    oteryn_protocol_oteryn::npc_service::CAPABILITY_NPC_SERVICE_V1,
    oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
    oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
    oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_EQUIP_DROP_V1,
    oteryn_protocol_oteryn::world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
    oteryn_protocol_oteryn::container_tree::CAPABILITY_CONTAINER_TREE_V1,
    oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1,
    oteryn_protocol_oteryn::attack::CAPABILITY_ATTACK_V1,
    oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
    oteryn_protocol_oteryn::logout::CAPABILITY_LOGOUT_V1,
    oteryn_protocol_oteryn::presentation::CAPABILITY_PRESENTATION_V1,
    oteryn_protocol_oteryn::capability_tables::CAPABILITY_WORLD_SPATIAL_FIELDS,
    oteryn_protocol_oteryn::pvp_expert::CAPABILITY_PVP_EXPERT_V1,
    oteryn_protocol_oteryn::cyclopedia_character::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
    oteryn_protocol_oteryn::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
    oteryn_protocol_oteryn::death_protection::CAPABILITY_DEATH_PROTECTION_V1,
    oteryn_protocol_oteryn::native_map_cues::CAPABILITY_NATIVE_MAP_CUES_V1,
    oteryn_protocol_oteryn::cyclopedia_character::CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1,
    oteryn_protocol_oteryn::cyclopedia_character::CAPABILITY_CYCLOPEDIA_DEATH_DETAILS_V1,
];

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    character_prep::declare_seeded(
        ROW,
        "level-21-sorcerer,level-625-knight,purchase-gold,vendor-and-arena-placement",
        "isolate Twist consumption on a legal Open PvP death",
    );
    match verdict::indexed_timeout(
        Duration::from_secs(1500),
        verdict::observe(journey(clients)),
    )
    .await
    {
        Ok(Ok(binding)) => evidence(&format!(
            "C20c_CHECK packet-and-fresh-admission PASS {binding}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario={ROW} status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=C20c.client status=FAIL evidence=journey-deadline"),
    }
}

struct PvpContext {
    url: String,
    accounts: [String; 2],
    characters: [[u8; 16]; 2],
    world: [u8; 16],
    channel: [u8; 16],
    scope_generation: u64,
}

impl PvpContext {
    fn clients<'a>(&'a self, core: &SeamClients<'a>) -> TestResult<SeamClients<'a>> {
        Ok(SeamClients {
            address: required("NODE_BOOT_PVP_ADDRESS")?.parse()?,
            url: &self.url,
            accounts: &self.accounts,
            characters: &self.characters,
            world: self.world,
            channel: self.channel,
            scope_generation: self.scope_generation,
            runtime: None,
            ..*core
        })
    }
}

async fn open_pvp_context(account_names: [&str; 2]) -> TestResult<PvpContext> {
    let url = required("NODE_BOOT_PVP_DATABASE_URL")?;
    let accounts = [required(account_names[0])?, required(account_names[1])?];
    let world_id = crate::node::uuid_bytes(&required("NODE_BOOT_PVP_WORLD_ID")?)
        .ok_or("invalid Open PvP world id")?;
    let channel = crate::node::uuid_bytes(&required("NODE_BOOT_PVP_CHANNEL_ID")?)
        .ok_or("invalid Open PvP channel id")?;
    let mut db = sqlx::PgConnection::connect(&url).await?;
    let open: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_spell_field_world_policies WHERE world_id=encode($1,'hex')::uuid AND world_policy_revision='policy-s3b-1' AND world_type=2)",
    ).bind(world_id.as_slice()).fetch_one(&mut db).await?;
    if !open {
        return Err("C20c requires the Open PvP world".into());
    }
    let generation: String = sqlx::query_scalar(
        "SELECT ownership_generation::text FROM game_runtime_scope_assignments WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid AND state=1",
    ).bind(world_id.as_slice()).bind(channel.as_slice()).fetch_one(&mut db).await?;
    let mut characters = [[0; 16]; 2];
    for (account, character) in accounts.iter().zip(&mut characters) {
        let found: Vec<Vec<u8>> = sqlx::query_scalar(
            "SELECT uuid_send(character_id) FROM game_character_roots WHERE account_id=$1::uuid AND world_id=encode($2,'hex')::uuid LIMIT 2",
        ).bind(account).bind(world_id.as_slice()).fetch_all(&mut db).await?;
        let [id] = found.as_slice() else {
            return Err("C20c requires exactly one character per Open PvP account".into());
        };
        *character = id.as_slice().try_into()?;
    }
    Ok(PvpContext {
        url,
        accounts,
        characters,
        world: world_id,
        channel,
        scope_generation: generation.parse()?,
    })
}

pub(super) async fn run_full(
    core: &SeamClients<'_>,
    world: &BundleWorld,
    metadata: &oteryn_world_bundle::bundle::Visited,
) -> TestResult {
    let context = open_pvp_context([
        "NODE_BOOT_C20C_FULL_ATTACKER",
        "NODE_BOOT_PVP_SECOND_ACCOUNT_ID",
    ])
    .await?;
    let clients = context.clients(core)?;
    full_e2ef6::run_blessing_death(&clients, world, &metadata.spawns, &metadata.npcs).await;
    release_row_characters(&clients).await
}

async fn journey(core: &SeamClients<'_>) -> TestResult<String> {
    let context =
        open_pvp_context(["NODE_BOOT_PVP_ACCOUNT_ID", "NODE_BOOT_C20C_PVP_ACCOUNT"]).await?;
    let clients = &context.clients(core)?;
    let characters = &context.characters;
    let mut db = sqlx::PgConnection::connect(&context.url).await?;
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let loaded = boot_world(
        bytes,
        &pin,
        WorldId::decode(&context.world)?,
        ChannelId::decode(&context.channel)?,
    )?;
    let world = &loaded.bundle;

    let socket = "NODE_BOOT_PVP_CONTROL_SOCKET";
    // Prepare the Knight while the victim is offline. Only the final arena
    // admission needs to overlap the victim's live session.
    let mut attacker = prepare_level(clients, 0xc4, 0, "c20c-knight").await?;
    let attacker_start = tile(attacker.world_spatial().actor_position)?;
    let attacker_inventory = inventory_contents(&attacker)?;
    let attacker_preparation_session = attacker.join_snapshot().game_session_id;
    release_checked(&mut attacker).await?;
    drop(attacker);

    let mut victim = prepare_level(clients, 0xc2, 1, "c20c-sorcerer").await?;
    relog(&mut victim, clients, 0xc2, 1).await?;
    assert_build(&mut victim, 21, 250, 480).await?;
    let (before, _, _, _) = protection(&mut victim).await?;
    if before.0.is_some() || !full_e2ef6::blessings(&mut victim).await?.is_empty() {
        return Err("C20c dedicated character already has a death or blessings".into());
    }
    let item_index = provisioning::item_index()?;
    let coins = [
        (provisioning::item_reference(&item_index, 3031)?.get(), 1),
        (provisioning::item_reference(&item_index, 3035)?.get(), 100),
        (
            provisioning::item_reference(&item_index, 3043)?.get(),
            CRYSTAL_GOLD,
        ),
    ];
    let funded_gold = carried_gold(&victim, &coins)?
        .checked_add(CRYSTAL_GOLD)
        .ok_or("C20c gold overflow")?;
    let unfunded_inventory = without_coins(&victim, &coins)?;
    victim.take_events();
    request_fixture_control_at(
        socket,
        uuid_text(victim.join_snapshot().game_session_id.as_bytes()),
        "--profile",
        "c20c-gold".to_owned(),
    )
    .await?;
    evidence("FIXTURE row=C20c.client profile=c20c-gold item=3043 quantity=1");
    assert_gold(&mut victim, &coins, funded_gold).await?;
    let mut funding_updates = 0;
    for event in victim.take_events() {
        match event {
            SessionEvent::Inventory(_) => funding_updates += 1,
            SessionEvent::ContainerViews(_) | SessionEvent::OpenContainer(_) => {
                return Err("C20c gold fixture emitted an unexpected container frame".into());
            }
            _ => {}
        }
    }
    if funding_updates != 1 || without_coins(&victim, &coins)? != unfunded_inventory {
        return Err("C20c gold fixture changed inventory outside the single gold grant".into());
    }
    let gorn = "oteryn:npc.gorn";
    let norf = "oteryn:npc.norf";
    let quentin = "oteryn:npc.quentin";
    let start = tile(victim.world_spatial().actor_position)?;
    let [gorn_stand, norf_stand, quentin_stand] = [gorn, norf, quentin].map(|seller| {
        let path = vendor_route(world, &metadata.npcs, &metadata.spawns, start, seller)?;
        planned_landing(world, start, &path)
    });
    let (gorn_stand, norf_stand, quentin_stand) = (gorn_stand?, norf_stand?, quentin_stand?);
    place_for_precondition(&mut victim, clients, (0xc3, 1), gorn_stand, gorn).await?;
    assert_gold(&mut victim, &coins, funded_gold).await?;
    let basket = provisioning::item_reference(&item_index, 2855)?;
    let rope = provisioning::item_reference(&item_index, 3003)?;
    let moved_rope = prepare_nested_basket(
        &mut victim,
        world,
        &metadata.npcs,
        &metadata.spawns,
        basket,
        rope,
    )
    .await?;
    let funded_gold = funded_gold - BASKET_PRICE - ROPE_PRICE;
    assert_gold(&mut victim, &coins, funded_gold).await?;
    place_for_precondition(&mut victim, clients, (0xc7, 1), norf_stand, norf).await?;
    assert_gold(&mut victim, &coins, funded_gold).await?;
    let placed_basket = open_nested_basket(&mut victim, basket).await?;
    if item_contents(&placed_basket.entries) != item_contents(&[moved_rope]) {
        return Err("C20c basket contents changed before the Norf purchase".into());
    }
    evidence("C20c_CHECK nested-container-setup PASS");
    let inventory_before_blessings = without_coins(&victim, &coins)?;
    victim.take_events();
    let vendor = buy(
        &mut victim,
        world,
        &metadata.npcs,
        &metadata.spawns,
        (norf, "Norf"),
        "The Spiritual Shielding",
    )
    .await?;
    assert_purchase_inventory(
        &mut victim,
        &coins,
        &inventory_before_blessings,
        &placed_basket,
        funded_gold - BLESSING_PRICE,
    )?;
    leave_vendor(&mut victim, vendor).await?;
    if full_e2ef6::blessings(&mut victim).await? != [SHIELDING] {
        return Err("C20c regular blessing purchase did not change ownership exactly".into());
    }
    evidence("C20c_CHECK shielding-purchase PASS");
    place_for_precondition(&mut victim, clients, (0xc8, 1), quentin_stand, quentin).await?;
    assert_gold(&mut victim, &coins, funded_gold - BLESSING_PRICE).await?;
    let placed_basket = open_nested_basket(&mut victim, basket).await?;
    if item_contents(&placed_basket.entries) != item_contents(&[moved_rope])
        || full_e2ef6::blessings(&mut victim).await? != [SHIELDING]
    {
        return Err("C20c Shielding or basket contents changed before the Quentin purchase".into());
    }
    let inventory_before_blessings = without_coins(&victim, &coins)?;
    victim.take_events();
    let vendor = buy(
        &mut victim,
        world,
        &metadata.npcs,
        &metadata.spawns,
        (quentin, "Quentin"),
        "Twist of Fate",
    )
    .await?;
    assert_purchase_inventory(
        &mut victim,
        &coins,
        &inventory_before_blessings,
        &placed_basket,
        funded_gold - 2 * BLESSING_PRICE,
    )?;
    leave_vendor(&mut victim, vendor).await?;
    if full_e2ef6::blessings(&mut victim).await? != [SHIELDING, TWIST] {
        return Err("C20c must hold both regular and Twist protections before the kill".into());
    }

    evidence("C20c_CHECK twist-purchase PASS");
    let victim_start = tile(victim.world_spatial().actor_position)?;
    let path = full_e2ef6::spawn_clear_route(world, victim_start, &metadata.spawns, |at| {
        full_e2ef6::pvp_victim_site(world, &metadata.spawns, at)
    })
    .ok_or("C20c no reachable PvP victim stand")?;
    let victim_stand = planned_landing(world, victim_start, &path)?;
    place_for_precondition(&mut victim, clients, (0xc6, 1), victim_stand, "pvp-victim").await?;
    assert_gold(&mut victim, &coins, funded_gold - 2 * BLESSING_PRICE).await?;
    let durable = open_nested_basket(&mut victim, basket).await?;
    if item_contents(&durable.entries) != item_contents(&[moved_rope])
        || full_e2ef6::blessings(&mut victim).await? != [SHIELDING, TWIST]
    {
        return Err(
            "C20c purchases or nested basket contents changed after fresh admission".into(),
        );
    }

    let backpack = durable_backpack(&mut db, &characters[1])
        .await?
        .ok_or("C20c pre-death backpack missing")?;
    let nested_before_death = durable_basket(&mut db, &backpack).await?;
    if !matches!(
        nested_before_death.as_slice(),
        [(_, Some(_), Some(definition), Some(1))] if definition == "oteryn:item.tibia.i3003"
    ) {
        return Err("C20c committed basket must contain exactly its purchased rope".into());
    }
    let mut attacker = full_e2ef6::while_keeping_alive(&mut victim, async {
        let path = full_e2ef6::spawn_clear_route(world, attacker_start, &metadata.spawns, |at| {
            full_e2ef6::pvp_attacker_site(world, victim_stand, at)
        })
        .ok_or("C20c no reachable PvP attacker stand")?;
        let attacker_stand = planned_landing(world, attacker_start, &path)?;
        place_released(clients, 0, attacker_stand, "pvp-attacker").await?;
        let attacker = connect_character_with_capabilities(clients, 0xc9, 0, CAPABILITIES).await?;
        if attacker.join_snapshot().game_session_id == attacker_preparation_session
            || tile(attacker.world_spatial().actor_position)? != attacker_stand
            || inventory_contents(&attacker)? != attacker_inventory
        {
            return Err("C20c attacker placement or inventory differs on fresh admission".into());
        }
        Ok(attacker)
    })
    .await?;
    assert_build(&mut attacker, 625, 9440, 3175).await?;
    let sword = provisioning::item_reference(&item_index, STARTER_SWORD)?;
    let inventory = attacker
        .inventory()
        .ok_or("C20c attacker inventory absent")?;
    if !inventory.equipment.iter().any(|entry| {
        entry.slot == oteryn_protocol_oteryn::item_view::EquipmentSlot::RightHand
            && entry.item.item_definition_ref == sword
            && entry.item.count.get() == 1
    }) {
        return Err("C20c Knight did not enter with its ordinary starter sword equipped".into());
    }
    verdict::Harness::global().progress("pvp-encounter");
    let (before, after) =
        full_e2ef6::drive_pvp_death(&mut victim, &mut attacker, world, &metadata.spawns, true)
            .await?;
    if after.0 >= before.0 || full_e2ef6::blessings(&mut victim).await? != [SHIELDING] {
        return Err(format!(
            "C20c PvP death did not lose XP and retain only Shielding: {before:?} -> {after:?}"
        )
        .into());
    }
    let (live, _, _, _) = protection(&mut victim).await?;
    let live = live
        .0
        .ok_or("death-protection server returned no latest death")?;
    if live.consumed != [TWIST] {
        return Err(format!(
            "C20c latest real death consumed unexpected protection: {:?}",
            live.consumed
        )
        .into());
    }
    let restored_position = victim.world_spatial().actor_position;
    let restored_health = victim
        .actor_vitals()
        .ok_or("C20c respawn vitals missing")?
        .health;
    let inventory_after_death = inventory_contents(&victim)?;
    relog(&mut victim, clients, 0xc5, 1).await?;
    if inventory_contents(&victim)? != inventory_after_death {
        return Err("C20c inventory changed between the death and fresh admission".into());
    }
    let (saved, bytes, command, sequence) = protection(&mut victim).await?;
    let blessings = full_e2ef6::blessings(&mut victim).await?;
    let progression = full_e2ef6::progress(&mut victim).await?;
    full_e2ef6::assert_durable_blessing_readback(clients, 1, &[SHIELDING.to_owned()], after).await?;
    let position = victim.world_spatial().actor_position;
    let health = victim.actor_vitals().map(|vitals| vitals.health);
    let receipt_matches = saved.0.as_ref() == Some(&live);
    if !receipt_matches
        || blessings != [SHIELDING]
        || progression != after
        || position != restored_position
        || health != Some(restored_health)
    {
        return Err(format!(
            "C20c relog mismatch: receipt_matches={receipt_matches} blessings={blessings:?} expected_blessing={SHIELDING} progression={progression:?} expected_progression={after:?} position={position:?} expected_position={restored_position:?} health={health:?} expected_health={restored_health}"
        ).into());
    }
    let (xp_lost, dropped_backpack): (i64, Option<String>) = sqlx::query_as(
        "SELECT receipt.experience_lost::bigint,
                (SELECT item_instance_id::text FROM game_player_death_item_records item
                  WHERE item.death_occurrence_id=receipt.death_occurrence_id
                    AND item.character_id=receipt.character_id AND item.operation=1
                    AND item.source_slot=9)
           FROM game_character_death_receipts receipt
          WHERE receipt.character_id=encode($1,'hex')::uuid
            AND receipt.death_occurrence_id=encode($2,'hex')::uuid",
    )
    .bind(characters[1].as_slice())
    .bind(live.occurrence.as_slice())
    .fetch_one(&mut db)
    .await?;
    let held_backpack = durable_backpack(&mut db, &characters[1]).await?;
    let expected_held = match dropped_backpack.as_deref() {
        Some(dropped) if dropped == backpack => None,
        None => Some(backpack.as_str()),
        Some(_) => return Err("C20c death dropped a different backpack".into()),
    };
    if held_backpack.as_deref() != expected_held
        || inventory_after_death.main_backpack.is_some() != expected_held.is_some()
        || durable_basket(&mut db, &backpack).await? != nested_before_death
        || u64::try_from(xp_lost)? != before.0 - after.0
    {
        return Err("C20c death changed unexpected custody, nested contents or experience".into());
    }
    evidence("C20c_CHECK post-death-custody PASS");
    let expected = TWIST;
    let session = uuid_text(victim.join_snapshot().game_session_id.as_bytes());
    let binding = format!(
        "session={session} command={command} sequence={sequence} frame_sha256={} expected_sha256={}",
        client_row_p20::hex(&Sha256::digest(&bytes)),
        client_row_p20::hex(&Sha256::digest(expected.as_bytes())),
    );
    release_checked(&mut victim).await?;
    let capture = required("NODE_BOOT_C20C_CAPTURE")?;
    for (name, payload) in [
        ("c20c-death-protection.bin", bytes.as_slice()),
        ("c20c-expected.txt", expected.as_bytes()),
        ("c20c-binding.txt", binding.as_bytes()),
    ] {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(Path::new(&capture).join(name))?
            .write_all(payload)?;
    }
    Ok(binding)
}

pub(super) async fn recent_deaths(client: &mut DevClientSession) -> TestResult<Vec<(i64, String)>> {
    use oteryn_dev_client::client_ui::cyclopedia_character as panel;
    use oteryn_protocol_oteryn::cyclopedia_character as wire;

    if !client
        .selected_capabilities()
        .contains(&wire::CAPABILITY_CYCLOPEDIA_DEATH_DETAILS_V1)
    {
        return Err("C20c did not negotiate detailed death history".into());
    }
    let mut view = panel::CyclopediaCharacterPanel {
        selected: true,
        limit: 50,
        extensions: panel::TabExtensions {
            death_details: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let command = panel::request(
        &mut view,
        panel::Intent::SelectTab(wire::CharacterTab::RecentDeaths),
    )
    .ok_or("C20c death-history request missing")?;
    let reply = client
        .session_mut()
        .gated_command(command.capability, command.kind, &command.payload)
        .await?;
    if reply.status != CommandStatus::Accepted || !panel::apply_result(&mut view, &reply) {
        return Err(format!(
            "C20c detailed death history unavailable: {:?}",
            view.feedback
        )
        .into());
    }
    view.history
        .into_iter()
        .map(|row| {
            let detail = row
                .death
                .ok_or("C20c RecentDeaths row omitted negotiated details")?;
            if detail.killer != "Arena One" || detail.most_damage != "Arena One" {
                return Err(format!("C20c RecentDeaths attribution differs: {detail:?}").into());
            }
            let expected = format!("Died at Level {} by Arena One", detail.level);
            if row.description != expected {
                return Err(format!("C20c RecentDeaths cause differs: {}", row.description).into());
            }
            Ok((row.at, row.description))
        })
        .collect()
}

fn carried_gold(client: &DevClientSession, coins: &[(u32, u64); 3]) -> TestResult<u64> {
    let inventory = client.inventory().ok_or("C20c inventory missing")?;
    Ok(inventory_gold(inventory, coins))
}

fn inventory_gold(inventory: &CharacterInventory, coins: &[(u32, u64); 3]) -> u64 {
    inventory
        .entries
        .iter()
        .map(|entry| {
            coins
                .iter()
                .find(|(id, _)| *id == entry.item_definition_ref.get())
                .map_or(0, |(_, value)| u64::from(entry.count.get()) * value)
        })
        .sum()
}

async fn assert_gold(
    client: &mut DevClientSession,
    coins: &[(u32, u64); 3],
    expected: u64,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let actual = carried_gold(client, coins)?;
        if actual == expected {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(
                format!("C20c carried gold differs: expected={expected} actual={actual}").into(),
            );
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

async fn prepare_level(
    clients: &SeamClients<'_>,
    tag: u8,
    index: usize,
    profile: &str,
) -> TestResult<DevClientSession> {
    let mut client = connect_character_with_capabilities(clients, tag, index, CAPABILITIES).await?;
    let before = full_e2ef6::progress(&mut client).await?;
    if before.1 != 1 {
        return Err(format!("C20c fixture expected a fresh level-1 character: {before:?}").into());
    }
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    request_fixture_control_at(
        "NODE_BOOT_PVP_CONTROL_SOCKET",
        session.clone(),
        "--profile",
        profile.to_owned(),
    )
    .await?;
    evidence(&format!(
        "FIXTURE row=C20c.client profile={profile} session={session}"
    ));
    Ok(client)
}

async fn assert_build(
    client: &mut DevClientSession,
    level: u32,
    health: u32,
    mana: u32,
) -> TestResult {
    let build = full_e2ef6::progress(client).await?;
    let vitals = client
        .actor_vitals()
        .ok_or("C20c prepared vitals missing")?;
    if build.1 != level
        || (
            vitals.health,
            vitals.max_health,
            vitals.mana,
            vitals.max_mana,
        ) != (health, health, mana, mana)
    {
        return Err(format!("C20c prepared build differs: level={level} health={health} mana={mana} observed={build:?}/{vitals:?}").into());
    }
    Ok(())
}

async fn buy(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    spawns: &oteryn_world_bundle::spawn::Table,
    (seller, display_name): (&str, &str),
    name: &str,
) -> TestResult<oteryn_dev_client::EntityRef> {
    let npc = approach_vendor(client, world, npcs, spawns, seller, display_name).await?;
    client_row_p20::talk(client, npc, "hi").await?;
    let (_, quote) = client_row_p20::talk(client, npc, name).await?;
    if quote
        != [format!(
            "Do you want to buy {name} at the price for your current level?"
        )]
    {
        return Err(format!("C20c {seller} quote differs: {quote:?}").into());
    }
    let (_, confirm) = client_row_p20::talk(client, npc, "yes").await?;
    if confirm != ["You have received the blessing."] {
        return Err(format!("C20c {seller} purchase refused: {confirm:?}").into());
    }
    Ok(npc)
}

async fn leave_vendor(
    client: &mut DevClientSession,
    npc: oteryn_dev_client::EntityRef,
) -> TestResult {
    use oteryn_dev_client::client_runtime::npc_shop;
    use oteryn_protocol_oteryn::npc_service as wire;

    tokio::time::sleep(Duration::from_millis(260)).await;
    let disposition = npc_shop::talk(
        client.session_mut(),
        &wire::NpcTalkIntent {
            npc_actor: npc,
            text: "bye".into(),
        },
    )
    .await?;
    if disposition != wire::NpcIntentDisposition::Ok {
        return Err(format!("C20c vendor farewell refused: {disposition:?}").into());
    }
    let delta = client
        .session_mut()
        .read_gated_delta(wire::STATE_DOMAIN_NPC_CONVERSATION, 1)
        .await?;
    let conversation = wire::decode_npc_conversation(&delta.payload)
        .map_err(|error| format!("C20c vendor farewell delta: {error:?}"))?;
    if conversation.open.is_some() {
        return Err("C20c vendor conversation remained open after farewell".into());
    }
    Ok(())
}

fn planned_landing(
    world: &BundleWorld,
    start: TilePos,
    path: &[StepDirection],
) -> TestResult<TilePos> {
    path.iter().try_fold(start, |at, &direction| {
        destination(world, at, direction).ok_or_else(|| "C20c route has no landing".into())
    })
}

fn vendor_route(
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    spawns: &oteryn_world_bundle::spawn::Table,
    from: TilePos,
    seller: &str,
) -> TestResult<Vec<StepDirection>> {
    let npc = npcs
        .npcs
        .iter()
        .find(|npc| npc.key == seller)
        .ok_or_else(|| format!("C20c {seller} absent from the compiled world"))?;
    let [placement] = npc.placements.as_slice() else {
        return Err(format!("C20c requires one authored {seller} placement").into());
    };
    full_e2ef6::spawn_clear_route(world, from, spawns, |at| {
        at.floor == placement.floor
            && at.x.abs_diff(placement.x).max(at.y.abs_diff(placement.y)) <= 3
    })
    .ok_or_else(|| format!("C20c no route to {seller}").into())
}

async fn approach_vendor(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    spawns: &oteryn_world_bundle::spawn::Table,
    seller: &str,
    display_name: &str,
) -> TestResult<oteryn_dev_client::EntityRef> {
    verdict::Harness::global().progress("vendor-route");
    let path = vendor_route(
        world,
        npcs,
        spawns,
        tile(client.world_spatial().actor_position)?,
        seller,
    )?;
    full_e2ef6::walk_once(client, world, &path).await?;
    let entities = client
        .world_entities()
        .ok_or("C20c NPC visibility missing")?;
    let mut named = entities.iter().filter(|entry| {
        entry.kind == oteryn_dev_client::EntityKind::Npc
            && entry
                .display_name
                .is_some_and(|label| label.as_str() == Ok(display_name))
    });
    let id = named
        .next()
        .ok_or_else(|| format!("C20c {seller} is absent"))?
        .entity;
    if named.next().is_some() {
        return Err(format!("C20c {seller} visibility is ambiguous").into());
    }
    Ok(harness_support::exact_visible_actor(entities.iter(), id, display_name)?.entity)
}

async fn prepare_nested_basket(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    spawns: &oteryn_world_bundle::spawn::Table,
    basket: NonZeroU32,
    rope: NonZeroU32,
) -> TestResult<oteryn_protocol_oteryn::item_view::ItemEntry> {
    use oteryn_dev_client::client_runtime::{inventory, npc_shop};
    use oteryn_protocol_oteryn::item_view::{ItemMoveDestination, ItemMoveOutcome};
    use oteryn_protocol_oteryn::npc_service as wire;

    let npc = approach_vendor(client, world, npcs, spawns, "oteryn:npc.gorn", "Gorn").await?;
    client_row_p20::talk(client, npc, "hi").await?;
    tokio::time::sleep(Duration::from_millis(260)).await;
    let reply = npc_shop::talk(
        client.session_mut(),
        &wire::NpcTalkIntent {
            npc_actor: npc,
            text: "trade".into(),
        },
    )
    .await?;
    if reply != wire::NpcIntentDisposition::Ok {
        return Err(format!("C20c Gorn trade dialog refused: {reply:?}").into());
    }
    let delta = client
        .session_mut()
        .read_gated_delta(wire::STATE_DOMAIN_NPC_TRADE_WINDOW, 1)
        .await?;
    let window = wire::decode_npc_trade_window(&delta.payload)
        .map_err(|error| format!("C20c Gorn trade window: {error:?}"))?;
    let (seller, catalogue_revision) = window.open.ok_or("C20c Gorn trade window closed")?;
    if seller != npc {
        return Err("C20c shop window has the wrong NPC actor".into());
    }
    let existing_handles = client
        .inventory()
        .ok_or("C20c initial shop inventory absent")?
        .entries
        .iter()
        .map(|entry| entry.handle)
        .collect::<Vec<_>>();
    for (definition, price) in [(basket, BASKET_PRICE), (rope, ROPE_PRICE)] {
        let (index, offer) = window
            .offers
            .iter()
            .enumerate()
            .find(|(_, offer)| {
                offer.side == wire::NpcTradeSide::Buy
                    && offer.item_definition_ref == definition.get()
            })
            .ok_or("C20c basket or rope offer missing")?;
        if u64::from(offer.unit_price) != price {
            return Err(format!(
                "C20c shop quote for {definition} was {}, expected {price}",
                offer.unit_price
            )
            .into());
        }
        tokio::time::sleep(Duration::from_millis(260)).await;
        let disposition = npc_shop::buy(
            client.session_mut(),
            &wire::NpcTradeIntent {
                npc_actor: npc,
                catalogue_revision,
                offer_index: u32::try_from(index)?,
                side: offer.side,
                quantity: 1,
                expected_unit_price: offer.unit_price,
            },
        )
        .await?;
        if disposition != wire::NpcIntentDisposition::Ok {
            return Err(format!("C20c shop buy for {definition} refused: {disposition:?}").into());
        }
    }
    leave_vendor(client, npc).await?;
    client.service_liveness(Duration::from_millis(500)).await?;
    let inventory = client.inventory().ok_or("C20c shop inventory absent")?;
    let bought: Vec<_> = inventory
        .entries
        .iter()
        .filter(|entry| {
            entry.item_definition_ref == rope && !existing_handles.contains(&entry.handle)
        })
        .collect();
    let [rope_entry] = bought.as_slice() else {
        return Err("C20c shop must deliver exactly one new rope instance".into());
    };
    if rope_entry.count.get() != 1 {
        return Err("C20c shop rope quantity differs".into());
    }
    let rope_entry = **rope_entry;
    let view = open_nested_basket(client, basket).await?;
    if !view.entries.is_empty() {
        return Err("C20c purchased basket was not empty".into());
    }
    verdict::Harness::global().progress("nested-container-move");
    let reply = inventory::send(
        client.session_mut(),
        inventory::MoveRequest {
            source: rope_entry.handle,
            destination: ItemMoveDestination::Container(view.container_handle, None),
            count: None,
        },
    )
    .await?
    .ok_or("C20c nested rope move capability unavailable")?;
    if reply.outcome != ItemMoveOutcome::Moved || reply.detail.is_some() {
        return Err(format!("C20c nested rope move refused: {reply:?}").into());
    }
    verdict::Harness::global().progress("nested-container-close");
    // The next admission verifies the durable contents after this typed move and close.
    let closed = client
        .session_mut()
        .container_view(ContainerViewIntent::Close {
            view_id: view.view_id,
        })
        .await?;
    if closed != Some(ContainerViewOutcome::Closed) {
        return Err(format!("C20c basket close refused: {closed:?}").into());
    }
    tokio::time::timeout(Duration::from_secs(5), async {
        while basket_view(client, view.container_handle).is_ok() {
            client.service_liveness(Duration::from_millis(25)).await?;
        }
        TestResult::Ok(())
    })
    .await
    .map_err(|_| "C20c basket close did not publish its view change")??;
    let inventory = client
        .inventory()
        .ok_or("C20c moved-rope inventory missing")?;
    if inventory
        .entries
        .iter()
        .any(|entry| entry.handle == rope_entry.handle)
        || !client.session_mut().take_duplicate_outcomes().is_empty()
    {
        return Err(
            "C20c nested move left the rope in the backpack or emitted a duplicate result".into(),
        );
    }
    Ok(rope_entry)
}

async fn open_nested_basket(
    client: &mut DevClientSession,
    definition: NonZeroU32,
) -> TestResult<ContainerView> {
    let inventory = client.inventory().ok_or("C20c basket inventory missing")?;
    let root = inventory
        .main_backpack
        .ok_or("C20c main backpack missing")?
        .handle;
    let mut baskets = inventory
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref == definition);
    let child = baskets.next().ok_or("C20c basket missing")?.handle;
    if baskets.next().is_some() {
        return Err("C20c inventory contains multiple baskets".into());
    }
    // The direct inventory already binds the parent and the exact child handle.
    // Keep only the basket open so a gold debit cannot defer a second view's refresh.
    let view = open_container(client, child).await?;
    if view.parent_handle != Some(root) {
        return Err("C20c basket was not presented beneath the main backpack".into());
    }
    Ok(view)
}

async fn open_container(
    client: &mut DevClientSession,
    handle: ItemHandle,
) -> TestResult<ContainerView> {
    let outcome = client
        .session_mut()
        .container_view(ContainerViewIntent::Open {
            handle,
            replace_view: None,
        })
        .await?;
    if outcome != Some(ContainerViewOutcome::Opened) {
        return Err(format!("C20c container {handle} refused open: {outcome:?}").into());
    }
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(view) = basket_view(client, handle) {
                return Ok(view.clone());
            }
            client.service_liveness(Duration::from_millis(25)).await?;
        }
    })
    .await
    .map_err(|_| "C20c opened container view did not arrive")?
}

fn basket_view(client: &mut DevClientSession, handle: ItemHandle) -> TestResult<&ContainerView> {
    client
        .session_mut()
        .container_views()
        .and_then(|state| {
            state
                .views
                .iter()
                .find(|view| view.container_handle == handle)
        })
        .ok_or_else(|| format!("C20c container view {handle} missing").into())
}

fn without_coins(
    client: &DevClientSession,
    coins: &[(u32, u64); 3],
) -> TestResult<CharacterInventory> {
    let mut view = client.inventory().ok_or("C20c inventory missing")?.clone();
    view.entries.retain(|entry| {
        !coins
            .iter()
            .any(|(coin, _)| *coin == entry.item_definition_ref.get())
    });
    Ok(view)
}

fn item_contents(entries: &[ItemEntry]) -> Vec<(u32, u32, u32)> {
    entries
        .iter()
        .map(|item| {
            (
                item.item_definition_ref.get(),
                item.count.get(),
                item.sub_type,
            )
        })
        .collect()
}

fn assert_purchase_inventory(
    client: &mut DevClientSession,
    coins: &[(u32, u64); 3],
    before: &CharacterInventory,
    nested: &ContainerView,
    expected_gold: u64,
) -> TestResult {
    let gold = carried_gold(client, coins)?;
    if gold != expected_gold {
        return Err(format!("C20c first purchase balance {gold}, expected {expected_gold}").into());
    }
    if &without_coins(client, coins)? != before
        || basket_view(client, nested.container_handle)? != nested
    {
        return Err("C20c blessing purchase changed non-gold inventory or nested contents".into());
    }
    let mut inventory_updates = 0;
    for event in client.take_events() {
        match event {
            SessionEvent::Inventory(delta) => {
                inventory_updates += 1;
                let mut snapshot = delta.value;
                if inventory_gold(&snapshot, coins) != expected_gold {
                    return Err("C20c first purchase inventory frame has the wrong balance".into());
                }
                snapshot.entries.retain(|entry| {
                    !coins
                        .iter()
                        .any(|(coin, _)| *coin == entry.item_definition_ref.get())
                });
                if &snapshot != before {
                    return Err(
                        "C20c blessing purchase emitted a collateral inventory frame".into(),
                    );
                }
            }
            SessionEvent::ContainerViews(delta) if !delta.value.views.contains(nested) => {
                return Err(
                    "C20c blessing purchase emitted a collateral nested-container frame".into(),
                );
            }
            SessionEvent::OpenContainer(_)
            | SessionEvent::NpcTradeWindow(_)
            | SessionEvent::NpcConversation(_) => {
                return Err(format!(
                    "C20c unexpected purchase frame in domain {}",
                    event.domain_id()
                )
                .into());
            }
            _ => {}
        }
    }
    if inventory_updates != 1 || !client.session_mut().take_duplicate_outcomes().is_empty() {
        return Err(format!("C20c purchase should have one inventory delta and no duplicate reply, observed {inventory_updates} inventory deltas").into());
    }
    Ok(())
}

async fn release_checked(client: &mut DevClientSession) -> TestResult {
    // Previous commands have checked their own publications. Inspect the deltas from logout.
    client.take_events();
    harness_support::asserted_logout(client, &required("NODE_BOOT_PVP_DATABASE_URL")?).await?;
    for event in client.take_events() {
        let domain = event.domain_id();
        if matches!(
            domain,
            oteryn_protocol_oteryn::item_view::STATE_DOMAIN_CHARACTER_INVENTORY
                | oteryn_protocol_oteryn::item_view::STATE_DOMAIN_OPEN_CONTAINER
                | oteryn_protocol_oteryn::container_tree::STATE_DOMAIN_CONTAINER_VIEWS
                | oteryn_protocol_oteryn::npc_service::STATE_DOMAIN_NPC_TRADE_WINDOW
                | oteryn_protocol_oteryn::npc_service::STATE_DOMAIN_NPC_CONVERSATION
        ) {
            return Err(format!("C20c unexpected logout publication in domain {domain}").into());
        }
    }
    Ok(())
}

#[derive(PartialEq, Eq)]
struct InventoryWitness {
    main_backpack: Option<ItemContents>,
    entries: Vec<ItemContents>,
    equipped: EquippedContents,
}

type ItemContents = (u32, u32, u32);
type EquippedContents = Vec<(
    oteryn_protocol_oteryn::item_view::EquipmentSlot,
    u32,
    u32,
    u32,
)>;
type DurableBasketEntry = (String, Option<String>, Option<String>, Option<i64>);

fn inventory_contents(client: &DevClientSession) -> TestResult<InventoryWitness> {
    let inventory = client
        .inventory()
        .ok_or("C20c committed inventory missing")?;
    let equipped = inventory
        .equipment
        .iter()
        .map(|entry| {
            (
                entry.slot,
                entry.item.item_definition_ref.get(),
                entry.item.count.get(),
                entry.item.sub_type,
            )
        })
        .collect();
    Ok(InventoryWitness {
        main_backpack: inventory.main_backpack.map(|entry| {
            (
                entry.item_definition_ref.get(),
                entry.count.get(),
                entry.sub_type,
            )
        }),
        entries: item_contents(&inventory.entries),
        equipped,
    })
}

async fn durable_backpack(
    db: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult<Option<String>> {
    Ok(sqlx::query_scalar(
        "SELECT item_instance_id::text FROM game_item_container_slots
          WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_optional(db)
    .await?)
}

async fn durable_basket(
    db: &mut sqlx::PgConnection,
    backpack: &str,
) -> TestResult<Vec<DurableBasketEntry>> {
    Ok(sqlx::query_as(
        "SELECT basket.item_instance_id::text, child.item_instance_id::text,
                child.definition_production_key, child.quantity::bigint
           FROM (
                 SELECT item_instance_id FROM game_item_container_entries
                  WHERE parent_item_instance_id=$1::uuid
                 UNION ALL
                 SELECT item_instance_id FROM game_item_nested_entries
                  WHERE parent_item_instance_id=$1::uuid
           ) basket_location
           JOIN game_item_instances basket ON basket.item_instance_id=basket_location.item_instance_id
           LEFT JOIN game_item_nested_entries contents ON contents.parent_item_instance_id=basket.item_instance_id
           LEFT JOIN game_item_instances child ON child.item_instance_id=contents.item_instance_id
          WHERE basket.definition_production_key='oteryn:item.tibia.i2855'
          ORDER BY basket.item_instance_id, child.item_instance_id",
    )
    .bind(backpack)
    .fetch_all(db)
    .await?)
}

async fn place_released(
    clients: &SeamClients<'_>,
    index: usize,
    at: TilePos,
    purpose: &str,
) -> TestResult {
    if !character_prep::place_released_character(clients, index, at).await? {
        return Err("C20c placement requires the released character's saved position".into());
    }
    evidence(&format!(
        "FIXTURE_PLACEMENT row=C20c purpose={purpose} tile={at:?}"
    ));
    Ok(())
}

async fn place_for_precondition(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    (tag, index): (u8, usize),
    at: TilePos,
    purpose: &str,
) -> TestResult {
    let before_inventory = inventory_contents(client)?;
    let previous = client.join_snapshot().game_session_id;
    release_checked(client).await?;
    place_released(clients, index, at, purpose).await?;
    verdict::Harness::global().progress("placed-admission");
    *client = connect_character_with_capabilities(clients, tag, index, CAPABILITIES).await?;
    if client.join_snapshot().game_session_id == previous
        || tile(client.world_spatial().actor_position)? != at
        || inventory_contents(client)? != before_inventory
    {
        return Err(
            "C20c placement changed inventory or did not persist on fresh admission".into(),
        );
    }
    Ok(())
}

async fn relog(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    tag: u8,
    index: usize,
) -> TestResult {
    let previous = client.join_snapshot().game_session_id;
    release_checked(client).await?;
    *client = connect_character_with_capabilities(clients, tag, index, CAPABILITIES).await?;
    if client.join_snapshot().game_session_id == previous {
        return Err("C20c relog reused the original session".into());
    }
    Ok(())
}

async fn protection(
    client: &mut DevClientSession,
) -> TestResult<(DeathProtectionReply, Vec<u8>, u64, u64)> {
    let (result, frame) = client
        .session_mut()
        .gated_command_with_frame(
            CAPABILITY_DEATH_PROTECTION_V1,
            COMMAND_TYPE_DEATH_PROTECTION_QUERY,
            &[],
        )
        .await?;
    if result.status != CommandStatus::Accepted {
        return Err(format!("death-protection query refused: {:?}", result.status).into());
    }
    let reply = DeathProtectionReply::decode(&result.payload)
        .ok_or("death-protection server payload was not canonical")?;
    Ok((reply, frame, result.command_id, result.server_sequence))
}
