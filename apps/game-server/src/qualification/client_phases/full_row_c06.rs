//! C06 full-row journey, derived from the matrix, Crystal re-audit, and the native
//! `rune_use_bridge`/`actor_spell` owners.
//!
//! Buy a blank rune from a served merchant, conjure Light Magic Missile charges and
//! prove the reagent debit, then spend a charge on a live enemy. Buy an eligible
//! Intense Healing Rune, heal the character, and prove an illegal hostile target
//! preserves the remaining charge. Fresh admission must retain the exact charges.
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellTarget};
use oteryn_protocol_oteryn::item_view::CharacterInventory;
use sqlx::Connection;
use std::collections::BTreeSet;
use std::num::NonZeroU32;

const DAMAGE_RUNE_ID: u32 = 3174;
const HEAL_RUNE_ID: u32 = 3152;
const BLANK_RUNE_ID: u32 = 3147;
const ORDINARY_CONJURE: &str = "adori min vis";
const CONJURED_CHARGES: u64 = 10;
const CONJURE_MANA_COST: u32 = 120;
// https://www.tibiawiki.com.br/wiki/Intense_Healing_Rune
const HEALING_RUNE_COOLDOWN: Duration = Duration::from_secs(2);
const XODET: &str = "oteryn:npc.xodet";
const XODET_CELL: (u16, u16, i8) = (32398, 32222, -7);
const XODET_WANDER_RADIUS: u32 = 2;
const XODET_STREET: TilePos = TilePos {
    x: 32398,
    y: 32226,
    floor: -7,
};

pub(super) const PREPARATION: character_prep::Seeded = character_prep::Seeded {
    profile: "c06-sorcerer",
    reason: "C06 tests native rune purchase, conjure and use at the authored spell eligibility level.",
};
const PREREQUISITES: &str = "level-15-sorcerer";

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    character_prep::declare_seeded("C06", PREREQUISITES, PREPARATION.reason);
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(240), verdict::observe(journey(clients)))
            .await;
    let result = result.unwrap_or_else(|_| {
        Err("step=journey observed=timeout-240s need=all-native-replies-and-deltas".into())
    });
    if let Err(error) = &result {
        evidence(&format!("C06_GAP {error}"));
    }
    evidence(&format!(
        "SEAM_EVIDENCE e2e_all scenario=C06.full status={} seconds={:.3} mode=seeded prerequisites={PREREQUISITES}{}",
        if result.is_ok() { "PASS" } else { "FAIL" },
        started.elapsed().as_secs_f64(),
        if result.is_ok() {
            ""
        } else {
            " evidence=required-actions-unproven-see-C06_GAP"
        }
    ));
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let caster =
        character_prep::dedicated_character(clients, "NODE_BOOT_C06_CASTER_ACCOUNT").await?;
    let (accounts, characters) = caster.replace_slot(clients, 1)?;
    let scope = SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let peer = character_prep::dedicated_character(&scope, "NODE_BOOT_C06_PEER_ACCOUNT").await?;
    let (accounts, characters) = peer.replace_slot(&scope, 0)?;
    // The packet account pool also contains fixtures for other rows.
    // C06 admits only its dedicated peer (slot 0) and caster (slot 1).
    let clients = &SeamClients {
        accounts: &accounts[..2],
        characters: &characters[..2],
        ..scope
    };
    if clients
        .accounts
        .iter()
        .any(|account| !requires_platform_grant(account))
    {
        return Err(super::full_row_c02::PLATFORM_ADMISSION_GAP.into());
    }
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let index = provisioning::item_index()?;
    let damage = provisioning::item_reference(&index, DAMAGE_RUNE_ID)?;
    let healing = provisioning::item_reference(&index, HEAL_RUNE_ID)?;
    let blank = provisioning::item_reference(&index, BLANK_RUNE_ID)?;
    let mut prepared = connect_world(clients, 0xc6).await?;
    let preparation_session = prepared.join_snapshot().game_session_id;
    evidence("FIXTURE row=C06.full profile=c06-sorcerer level=15 gold_item=3035 gold_count=3 purpose=live-rune-purchase");
    request_fixture_control(
        uuid_text(preparation_session.as_bytes()),
        "--profile",
        PREPARATION.profile.to_owned(),
    )
    .await?;
    harness_support::asserted_logout(&mut prepared, clients.url).await?;
    drop(prepared);
    let mut client = connect_world(clients, 0xc6).await?;
    if client.join_snapshot().game_session_id == preparation_session {
        return Err("C06 funding reused its preparation session".into());
    }
    let vitals = client.actor_vitals().ok_or("C06 seeded vitals absent")?;
    if (vitals.max_health, vitals.max_mana) != (220, 300) {
        return Err(format!("C06 level-15 Sorcerer maxima mismatch: {vitals:?}").into());
    }
    let platinum = provisioning::item_reference(&index, 3035)?;
    if quantity(&client, platinum)? != 3 {
        return Err("C06 admission needs exactly three fixture platinum coins".into());
    }
    // Buy both inputs from the live shop before leaving town for combat.
    acquire(&mut client, world, &metadata.npcs, blank, BLANK_RUNE_ID, 2)
        .await
        .map_err(|error| format!("step=1 item={BLANK_RUNE_ID} {error}"))?;
    acquire(&mut client, world, &metadata.npcs, healing, HEAL_RUNE_ID, 2)
        .await
        .map_err(|error| format!("step=1 item={HEAL_RUNE_ID} {error}"))?;
    check(1, client.last_server_sequence());

    let spell = conjure_index(&mut client)?;
    let blank_before = quantity(&client, blank)?;
    let damage_on_entry = quantity(&client, damage)?;
    let mana = client
        .actor_vitals()
        .ok_or("step=2 observed=no-vitals")?
        .mana;
    let expected_mana = mana
        .checked_sub(CONJURE_MANA_COST)
        .ok_or("step=2 insufficient pre-cast mana")?;
    let before_conjure = client.inventory().cloned().ok_or("C06 conjure inventory absent")?;
    client.take_events();
    let cast = client.cast_spell(spell, SpellTarget::None, false).await?;
    if cast.status != CommandStatus::Accepted
        || cast.disposition != SpellCastDisposition::Cast
        || cast
            .actor_vitals_delta
            .as_ref()
            .is_none_or(|delta| delta.value.mana != expected_mana)
    {
        return Err(format!("step=2 observed={cast:?} need=Cast-with-mana-{expected_mana}").into());
    }
    let damage_before = damage_on_entry + CONJURED_CHARGES;
    let blank_after = blank_before.checked_sub(1).ok_or("blank rune absent")?;
    if client
        .actor_vitals()
        .is_none_or(|vitals| vitals.mana != expected_mana)
    {
        return Err(format!("step=2 post-cast vitals did not apply mana {expected_mana}").into());
    }
    inventory_wait(
        &mut client,
        cast.result_server_sequence,
        &[(blank, blank_after), (damage, damage_before)],
    )
    .await?;
    assert_inventory_collateral(&client, &before_conjure, &[blank, damage])?;
    let refused = client.cast_spell(spell, SpellTarget::None, false).await?;
    evidence(&format!("C06_CONJURE_REPEAT_RESULT {refused:?}"));
    if refused.status != CommandStatus::Accepted
        || refused.disposition != SpellCastDisposition::CoolingDown
        || refused.actor_vitals_delta.is_some()
    {
        return Err(format!("step=2 expected a typed cooldown refusal, got {refused:?}").into());
    }
    drain_after(&mut client, refused.result_server_sequence).await?;
    if client
        .actor_vitals()
        .is_none_or(|v| v.mana != expected_mana)
        || quantity(&client, damage)? != damage_before
        || quantity(&client, blank)? != blank_before - 1
    {
        return Err(
            format!("step=2 observed=repeat:{refused:?} need=CoolingDown-unchanged").into(),
        );
    }
    check(2, refused.result_server_sequence);

    require_rune_eligibility(&mut client, DAMAGE_RUNE_ID, 3)?;
    travel_to_spawn(&mut client, world, &metadata.spawns, "oteryn:creature.rat")
        .await
        .map_err(|error| format!("step=3 observed=reach-rune-target:{error}"))?;
    let position = client.world_spatial().actor_position;
    let target = client
        .world_entities()
        .and_then(|entities| {
            entities.iter().find(|e| {
                e.kind == oteryn_dev_client::EntityKind::Creature
                    && e.position.floor == position.floor
                    && e.position
                        .x
                        .abs_diff(position.x)
                        .max(e.position.y.abs_diff(position.y))
                        <= 1
            })
        })
        .cloned()
        .ok_or("step=3 observed=no-visible-creature need=authored-target")?;
    let health_before = target_health(&client, target.entity)
        .ok_or("step=3 observed=no-target-health need=entity-detail")?;
    client.take_events();
    let (disposition, sequence) = use_rune(&mut client, damage, Some(target.entity)).await?;
    if disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed {
        return Err(format!("step=3 observed={disposition:?} need=Committed").into());
    }
    wait_paid_effect(&mut client, damage, damage_before - 1, "step=3 targeted damage", |event| {
        let SessionEvent::WorldSpatialEntities(delta) = event else { return false };
        delta.value.update.iter().any(|entry| {
            entry.entity == target.entity && matches!(entry.detail,
                oteryn_dev_client::EntityDetail::Actor { health_percent, .. } if health_percent < health_before)
        }) || (delta.value.leave.contains(&target.entity)
            && delta.value.enter.iter().any(|entry| {
                entry.position == target.position && entry.kind == oteryn_dev_client::EntityKind::Corpse
            }))
    }).await?;
    check(3, sequence);

    require_rune_eligibility(&mut client, HEAL_RUNE_ID, 4)?;
    travel_to_spawn(&mut client, world, &metadata.spawns, "oteryn:creature.rat").await?;
    let entities = client
        .world_entities()
        .ok_or("step=4 observed=no-entity-view")?;
    if !entities.iter().any(|entry| {
        entry.kind == oteryn_dev_client::EntityKind::Creature
            && entry.position.floor == client.world_spatial().actor_position.floor
    }) {
        return Err("step=4 observed=no-visible-healing-encounter".into());
    }
    let caster = entities
        .iter()
        .find(|entity| &entity.entity.identity == entities.own_identity())
        .map(|entry| entry.entity)
        .ok_or("step=4 observed=no-self-entity-for-healing-rune")?;
    let full = client
        .actor_vitals()
        .ok_or("step=4 observed=no-vitals")?
        .health;
    client.session_mut().attack_target(None).await?;
    let damaged = wait_self_health_below(&mut client, full).await?;
    let heal_before = quantity(&client, healing)?;
    client.take_events();
    let (disposition, sequence) = use_rune(&mut client, healing, Some(caster)).await?;
    if disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed {
        return Err(format!(
            "step=4 observed={disposition:?};need=Committed-intense-healing-rune-3152"
        )
        .into());
    }
    // Pace the next command from the confirmed cast using the Global duration.
    let cooldown_until = tokio::time::Instant::now() + HEALING_RUNE_COOLDOWN;
    wait_paid_effect(
        &mut client,
        healing,
        heal_before - 1,
        "step=4 self healing",
        |event| matches!(event, SessionEvent::ActorVitals(delta) if delta.value.health > damaged),
    )
    .await?;
    check(4, sequence);

    // Move to a protection tile before baselining health, then use a nearby
    // passive player as the illegal target. Rat attacks cannot race the probe.
    let mut peer =
        super::full_e2ef4::keep_alive(&mut client, connect_character(clients, 0xc8, 0)).await?;
    let peer_position = tile(peer.world_spatial().actor_position)?;
    let peer_identity = *peer
        .world_entities()
        .ok_or("step=5 missing peer spatial view")?
        .own_identity();
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        at != peer_position
            && at.floor == peer_position.floor
            && at
                .x
                .abs_diff(peer_position.x)
                .max(at.y.abs_diff(peer_position.y))
                <= 1
            && world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|cell| cell.protection_zone())
    })
    .ok_or("step=5 no protection tile next to passive target")?;
    super::full_e2ef4::keep_alive(
        &mut peer,
        harness_support::route_step(&mut client, world, &path),
    )
    .await?;
    if let Some(remaining) = cooldown_until.checked_duration_since(tokio::time::Instant::now()) {
        client.service_liveness(remaining).await?;
    }
    let target = client
        .world_entities()
        .and_then(|entities| {
            entities
                .iter()
                .find(|entry| entry.entity.identity == peer_identity)
        })
        .ok_or("step=5 passive target not visible")?
        .entity;
    let charges = quantity(&client, healing)?;
    let inventory_before = client
        .inventory()
        .cloned()
        .ok_or("step=5 inventory absent")?;
    let before = client
        .actor_vitals()
        .copied()
        .ok_or("step=5 observed=no-vitals")?;
    client.take_events();
    let (illegal, sequence) = super::full_e2ef4::keep_alive(&mut peer, async {
        let outcome = use_rune(&mut client, healing, Some(target)).await?;
        drain_after(&mut client, outcome.1).await?;
        Ok(outcome)
    })
    .await?;
    if illegal != oteryn_protocol_oteryn::world_object::UseDisposition::TargetIllegal
        || quantity(&client, healing)? != charges
        || client.inventory() != Some(&inventory_before)
        || client.actor_vitals() != Some(&before)
    {
        return Err(format!(
            "step=5 observed=reply:{illegal:?}/charges:{}/health:{} need=TargetIllegal-and-unchanged-inventory-and-vitals",
            quantity(&client, healing)?,
            client.actor_vitals().map_or(0, |v| v.health)
        )
        .into());
    }
    check(5, sequence);
    super::full_e2ef4::keep_alive(
        &mut client,
        harness_support::asserted_logout(&mut peer, clients.url),
    )
    .await?;

    let unlocked = tokio::time::Instant::now() + Duration::from_secs(90);
    while client
        .session_mut()
        .combat_state()
        .is_none_or(|state| state.in_fight)
    {
        if tokio::time::Instant::now() >= unlocked {
            return Err("C06 combat lock never published its expiry".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    }
    let old = client.join_snapshot().game_session_id;
    let character = clients.characters[1];
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let before_items = client_row_c06::carried_items(&mut database, character).await?;
    let before_inventory = client
        .inventory()
        .cloned()
        .ok_or("C06 pre-logout inventory absent")?;
    let before_vitals = client
        .actor_vitals()
        .copied()
        .ok_or("C06 pre-logout vitals absent")?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    if client.inventory() != Some(&before_inventory)
        || client.actor_vitals() != Some(&before_vitals)
    {
        return Err("C06 client state changed during logout".into());
    }
    client_row_c06::check_committed_vitals(&mut database, character, before_vitals).await?;
    drop(client);
    let mut fresh = connect_world(clients, 0xc7).await?;
    if fresh.join_snapshot().game_session_id == old
        || quantity(&fresh, damage)? != damage_before - 1
        || quantity(&fresh, healing)? != charges
        || quantity(&fresh, blank)? != blank_before - 1
    {
        return Err(
            "step=6 observed=fresh-custody-mismatch need=durable-rune-charges-and-conjured-items"
                .into(),
        );
    }
    let fresh_vitals = *fresh.actor_vitals().ok_or("C06 fresh vitals absent")?;
    client_row_c06::check_durable_state(
        &before_inventory,
        before_vitals,
        fresh.inventory().ok_or("C06 fresh inventory absent")?,
        fresh_vitals,
    )?;
    client_row_c06::check_committed_vitals(&mut database, character, fresh_vitals).await?;
    if client_row_c06::carried_items(&mut database, character).await? != before_items {
        return Err("C06 durable item custody changed across admission".into());
    }
    check(6, fresh.last_server_sequence());
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    Ok(())
}

fn conjure_index(client: &mut DevClientSession) -> TestResult<NonZeroU32> {
    let catalogue = client
        .session_mut()
        .spell_catalog()?
        .ok_or("step=2 observed=no-spell-catalog")?;
    catalogue
        .entries
        .iter()
        .find(|entry| {
            entry.words == ORDINARY_CONJURE && entry.available && entry.rune_item.is_none()
        })
        .and_then(|entry| NonZeroU32::new(entry.cast_index))
        .ok_or_else(|| {
            format!("step=2 observed=no-eligible-conjure need={ORDINARY_CONJURE}").into()
        })
}

fn require_rune_eligibility(
    client: &mut DevClientSession,
    item_id: u32,
    step: usize,
) -> TestResult<oteryn_protocol_oteryn::actor_spell_catalog::SpellCatalogEntry> {
    let catalog = client
        .session_mut()
        .spell_catalog()?
        .ok_or("no served spell catalogue")?;
    let rune = catalog
        .entries
        .into_iter()
        .find(|entry| entry.rune_item == Some(item_id))
        .ok_or_else(|| {
            format!("step={step} observed=rune-{item_id}-missing-from-served-catalogue")
        })?;
    if rune.available {
        Ok(rune)
    } else {
        Err(format!(
            "step={step} observed=rune-{item_id}-unavailable;need={}-eligibility;level={}",
            rune.name, rune.level
        )
        .into())
    }
}

fn quantity(client: &DevClientSession, reference: NonZeroU32) -> TestResult<u64> {
    Ok(inventory_quantity(
        client.inventory().ok_or("inventory absent")?,
        reference,
    ))
}

fn inventory_quantity(
    inventory: &oteryn_protocol_oteryn::item_view::CharacterInventory,
    reference: NonZeroU32,
) -> u64 {
    inventory
        .entries
        .iter()
        .filter(|e| e.item_definition_ref == reference)
        .map(|e| u64::from(e.count.get()))
        .sum()
}
fn handle(
    client: &DevClientSession,
    reference: NonZeroU32,
) -> TestResult<oteryn_protocol_oteryn::item_view::ItemHandle> {
    client
        .inventory()
        .and_then(|v| {
            v.entries
                .iter()
                .find(|e| e.item_definition_ref == reference)
        })
        .map(|e| e.handle)
        .ok_or_else(|| "rune handle absent".into())
}
fn target_health(
    client: &DevClientSession,
    target: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> Option<u8> {
    match client.world_entities()?.get(&target)?.detail {
        oteryn_protocol_oteryn::world_spatial_entities::EntityDetail::Actor {
            health_percent,
            ..
        } => Some(health_percent),
        _ => None,
    }
}
fn check(step: usize, sequence: u64) {
    evidence(&format!(
        "C06_CHECK step={step} PASS server_sequence={sequence}"
    ));
}

fn seller_gap(item_id: u32, declared: usize, placed: usize) -> String {
    format!(
        "observed=no-reachable-seller-{item_id};declared={declared};placed={placed};need=walkable-path-to-item-seller"
    )
}

#[test]
fn c06_gap_distinguishes_missing_placement_from_missing_route() {
    assert!(seller_gap(3174, 30, 0).contains("declared=30;placed=0"));
    assert!(seller_gap(3174, 30, 1).contains("declared=30;placed=1"));
}

pub(super) async fn acquire(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    reference: NonZeroU32,
    item_id: u32,
    units: u32,
) -> TestResult<u64> {
    use oteryn_protocol_oteryn::npc_service as wire;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let trades: serde_json::Value = serde_json::from_slice(&std::fs::read(
        root.join("content/services/trade/trade-00000-00323.json"),
    )?)?;
    let key = format!("oteryn:item.tibia.i{item_id}");
    let sellers: BTreeSet<String> = trades["records"]
        .as_array()
        .ok_or("trade records absent")?
        .iter()
        .filter_map(|r| {
            r["declaration"]["offers"]
                .as_array()?
                .iter()
                .any(|o| o["direction"] == "SellToPlayer" && o["item"]["key"] == key)
                .then(|| {
                    r["declaration"]["identity"]["key"]
                        .as_str()?
                        .strip_prefix("oteryn:service.trade.")
                        .map(|n| format!("oteryn:npc.{n}"))
                })?
        })
        .collect();
    let here = tile(client.world_spatial().actor_position)?;
    let npc = npcs
        .npcs
        .iter()
        .find(|npc| {
            npc.key == XODET
                && sellers.contains(&npc.key)
                && npc
                    .placements
                    .iter()
                    .any(|p| (p.x, p.y, p.floor) == XODET_CELL)
        })
        .ok_or_else(|| seller_gap(item_id, sellers.len(), 0))?;
    let path = route(world, here, |at| at == XODET_STREET)
        .ok_or_else(|| format!("{};from={here:?}", seller_gap(item_id, sellers.len(), 1)))?;
    harness_support::route_step(client, world, &path).await?;
    let position = client.world_spatial().actor_position;
    if tile(position)? != XODET_STREET {
        return Err("C06 did not reach the authored Xodet street approach".into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let actor = loop {
        let actor = client.world_entities().and_then(|entities| {
            let mut candidates = entities.iter().filter(|entry| {
                entry.kind == oteryn_dev_client::EntityKind::Npc
                    && entry.position.floor == position.floor
                    && entry
                        .position
                        .x
                        .abs_diff(position.x)
                        .max(entry.position.y.abs_diff(position.y))
                        <= wire::TALK_RANGE_TILES
                    && entry
                        .display_name
                        .is_some_and(|name| name.as_str().is_ok_and(|name| name == "Xodet"))
                    && npc.placements.iter().any(|p| {
                        (p.x, p.y, p.floor) == XODET_CELL
                            && position.floor == -i16::from(p.floor)
                            && entry
                                .position
                                .x
                                .abs_diff(i32::from(p.x))
                                .max(entry.position.y.abs_diff(i32::from(p.y)))
                                <= XODET_WANDER_RADIUS
                    })
            });
            let entry = candidates.next()?;
            candidates.next().is_none().then_some(entry.entity)
        });
        if let Some(actor) = actor {
            break actor;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("need=unique-visible-Xodet-within-talk-range".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    };
    for text in ["hi", "trade"] {
        let payload = wire::encode_npc_talk_intent(&wire::NpcTalkIntent {
            npc_actor: actor,
            text: text.into(),
        })
        .map_err(|error| format!("encode talk-{text}: {error:?}"))?;
        assert_npc_result(client, wire::COMMAND_TYPE_NPC_TALK_INTENT, &payload).await?;
    }
    let delta = client
        .session_mut()
        .read_gated_delta(wire::STATE_DOMAIN_NPC_TRADE_WINDOW, 1)
        .await?;
    let details = client
        .selected_capabilities()
        .contains(&oteryn_protocol_oteryn::trade_details::CAPABILITY_TRADE_DETAILS_V1);
    let window = wire::decode_npc_trade_window_for(&delta.payload, details)
        .map_err(|e| format!("trade window: {e:?}"))?;
    let (window_actor, catalogue_revision) = window.open.ok_or("trade closed")?;
    if window_actor != actor {
        return Err(format!(
            "C06 trade window actor {window_actor:?} differs from Xodet {actor:?}"
        )
        .into());
    }
    let mut offers = window.offers.iter().enumerate().filter(|(_, offer)| {
        offer.side == wire::NpcTradeSide::Buy && offer.item_definition_ref == reference.get()
    });
    let (i, offer) = offers
        .next()
        .ok_or_else(|| format!("observed=item-{item_id}-not-offered"))?;
    if offers.next().is_some() {
        return Err(format!("C06 duplicate Xodet offer for {item_id}").into());
    }
    // Global Xodet prices: TibiaWiki lists blank runes at 10 gp and intense healing at 95 gp.
    let unit_price = match item_id {
        // https://www.tibiawiki.com.br/wiki/Light_Magic_Missile_Rune
        DAMAGE_RUNE_ID => 4,
        BLANK_RUNE_ID => 10,
        HEAL_RUNE_ID => 95,
        _ => return Err(format!("unexpected C06 purchase item {item_id}").into()),
    };
    if offer.unit_price != unit_price || offer.count != 1 {
        return Err(format!("C06 wrong Xodet offer for {item_id}: {offer:?}").into());
    }
    let before = quantity(client, reference)?;
    let items = provisioning::item_index()?;
    let coin_refs = [
        provisioning::item_reference(&items, 3031)?,
        provisioning::item_reference(&items, 3035)?,
        provisioning::item_reference(&items, 3043)?,
    ];
    let money = |client: &DevClientSession| -> TestResult<u64> {
        Ok(quantity(client, coin_refs[0])?
            + 100 * quantity(client, coin_refs[1])?
            + 10_000 * quantity(client, coin_refs[2])?)
    };
    let expected_money = money(client)?
        .checked_sub(u64::from(unit_price) * u64::from(units))
        .ok_or("C06 purchase was not funded in carried coins")?;
    let before_purchase = client.inventory().cloned().ok_or("C06 purchase inventory absent")?;
    client.take_events();
    let payload = wire::encode_npc_trade_intent(&wire::NpcTradeIntent {
        npc_actor: actor,
        catalogue_revision,
        offer_index: u32::try_from(i)?,
        side: offer.side,
        quantity: units,
        expected_unit_price: unit_price,
    })
    .map_err(|error| format!("encode buy-{item_id}: {error:?}"))?;
    let receipt = assert_npc_result(client, wire::COMMAND_TYPE_NPC_TRADE_INTENT, &payload).await?;
    let sequence =
        inventory_wait(client, receipt, &[(reference, before + u64::from(units))]).await?;
    assert_inventory_collateral(
        client,
        &before_purchase,
        &[reference, coin_refs[0], coin_refs[1], coin_refs[2]],
    )?;
    if money(client)? != expected_money {
        return Err(format!("C06 purchase debit mismatch for {item_id}").into());
    }
    Ok(sequence)
}

fn assert_inventory_collateral(
    client: &DevClientSession,
    before: &CharacterInventory,
    changed_entries: &[NonZeroU32],
) -> TestResult {
    let after = client.inventory().ok_or("C06 inventory disappeared")?;
    let before_other = before.entries.iter().filter(|entry| {
        !changed_entries.contains(&entry.item_definition_ref)
    });
    let after_other = after.entries.iter().filter(|entry| {
        !changed_entries.contains(&entry.item_definition_ref)
    });
    if before.main_backpack != after.main_backpack
        || before.equipment != after.equipment
        || !before_other.eq(after_other)
    {
        return Err("C06 command changed unrelated carried items or equipment".into());
    }
    Ok(())
}

async fn assert_npc_result(
    client: &mut DevClientSession,
    command_type: u32,
    payload: &[u8],
) -> TestResult<u64> {
    use oteryn_protocol_oteryn::npc_service as wire;
    let reply = client
        .session_mut()
        .gated_command(wire::CAPABILITY_NPC_SERVICE_V1, command_type, payload)
        .await?;
    let disposition = wire::decode_npc_intent_result(&reply.payload);
    evidence(&format!(
        "C06_NPC_RESULT command_type={command_type} command_id={} server_sequence={} status={:?} disposition={disposition:?}",
        reply.command_id, reply.server_sequence, reply.status,
    ));
    if reply.status != CommandStatus::Accepted
        || !matches!(disposition, Ok(wire::NpcIntentDisposition::Ok))
    {
        return Err(format!("C06 NPC command {command_type} failed: {reply:?}").into());
    }
    Ok(reply.server_sequence)
}

async fn use_rune(
    client: &mut DevClientSession,
    reference: NonZeroU32,
    entity: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
) -> TestResult<(oteryn_protocol_oteryn::world_object::UseDisposition, u64)> {
    use oteryn_protocol_oteryn::world_object as wire;
    let payload = wire::encode_item_use_intent(&wire::UseIntent {
        target: wire::UseTarget::Item(handle(client, reference)?),
        use_with: entity,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(|e| format!("rune encode: {e:?}"))?;
    let reply = client.session_mut().world_context_use(&payload).await?;
    evidence(&format!(
        "C06_USE_RESULT command_id={} server_sequence={} status={:?} payload={:?}",
        reply.command_id, reply.server_sequence, reply.status, reply.payload
    ));
    let (payload, _) = oteryn_protocol_oteryn::refusal_detail::split_refusal_detail(&reply.payload)
        .map_err(|e| format!("rune refusal: {e:?}"))?;
    let disposition =
        wire::decode_use_result(payload).map_err(|e| format!("rune result: {e:?}"))?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "rune command status={:?} disposition={disposition:?}",
            reply.status
        )
        .into());
    }
    Ok((disposition, reply.server_sequence))
}

async fn drain_after(client: &mut DevClientSession, sequence: u64) -> TestResult {
    // A quiet refusal has no state delta. A subsequent real command drains
    // the earlier command's pushes without requiring unrelated combat traffic.
    let reply = client.session_mut().attack_target(None).await?;
    if reply.status != CommandStatus::Accepted
        || reply.disposition != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok
        || reply.result_server_sequence <= sequence
    {
        return Err(format!("refusal readback after sequence {sequence} failed: {reply:?}").into());
    }
    for event in client.take_events() {
        if matches!(
            event,
            SessionEvent::Inventory(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_)
                | SessionEvent::ItemEffects(_)
        ) {
            return Err(
                format!("unexpected item publication after refusal {sequence}: {event:?}").into(),
            );
        }
    }
    Ok(())
}
async fn inventory_wait(
    client: &mut DevClientSession,
    after_sequence: u64,
    expected: &[(NonZeroU32, u64)],
) -> TestResult<u64> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let mut sequence = None;
        for event in client.take_events() {
            if let SessionEvent::Inventory(delta) = event {
                if delta.server_sequence <= after_sequence {
                    return Err(format!(
                        "inventory publication at {} preceded command result at {after_sequence}",
                        delta.server_sequence
                    )
                    .into());
                }
                if sequence.is_some() {
                    return Err(format!(
                        "extra inventory publication at server_sequence={}",
                        delta.server_sequence
                    )
                    .into());
                }
                for &(item, count) in expected {
                    let actual = inventory_quantity(&delta.value, item);
                    if actual != count {
                        return Err(format!(
                            "first inventory publication server_sequence={} item={item} count={actual} expected={count}",
                            delta.server_sequence
                        ).into());
                    }
                }
                sequence = Some(delta.server_sequence);
            }
        }
        if let Some(sequence) = sequence {
            return Ok(sequence);
        }
        if tokio::time::Instant::now() >= deadline {
            let observed = expected
                .iter()
                .map(|&(item, _)| quantity(client, item))
                .collect::<TestResult<Vec<_>>>()?;
            return Err(format!("inventory delta observed={observed:?} need={expected:?}").into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
}
async fn wait_self_health_below(client: &mut DevClientSession, n: u32) -> TestResult<u32> {
    wait_self_health(client, |v| v < n, "below").await
}
async fn wait_self_health(
    client: &mut DevClientSession,
    ok: impl Fn(u32) -> bool,
    label: &str,
) -> TestResult<u32> {
    let d = tokio::time::Instant::now() + Duration::from_secs(30);
    loop {
        client.service_liveness(Duration::from_millis(30)).await?;
        for e in client.take_events() {
            if let SessionEvent::ActorVitals(x) = e
                && ok(x.value.health)
            {
                return Ok(x.value.health);
            }
        }
        if tokio::time::Instant::now() >= d {
            return Err(format!("health delta not {label} threshold").into());
        }
    }
}
async fn wait_paid_effect(
    client: &mut DevClientSession,
    rune: NonZeroU32,
    expected: u64,
    action: &str,
    mut proves_effect: impl FnMut(&SessionEvent) -> bool,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut effect_seen = false;
    let mut inventory_seen = false;
    loop {
        for event in client.take_events() {
            effect_seen |= proves_effect(&event);
            inventory_seen |= matches!(event, SessionEvent::Inventory(_));
        }
        let observed = quantity(client, rune)?;
        if effect_seen && inventory_seen && observed == expected {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "{action}: effect={effect_seen};inventory-delta={inventory_seen};charges={observed};expected={expected}"
            ).into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn production_item_ids_are_distinct() -> TestResult {
        let i = provisioning::item_index()?;
        let refs = [DAMAGE_RUNE_ID, HEAL_RUNE_ID, BLANK_RUNE_ID]
            .map(|id| provisioning::item_reference(&i, id))
            .into_iter()
            .collect::<Result<BTreeSet<_>, _>>()?;
        assert_eq!(refs.len(), 3);
        Ok(())
    }
}
