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
use oteryn_protocol_oteryn::item_view::EquipmentSlot;
use std::collections::BTreeSet;
use std::num::NonZeroU32;

const DAMAGE_RUNE_ID: u32 = 3174;
const HEAL_RUNE_ID: u32 = 3152;
const BLANK_RUNE_ID: u32 = 3147;
/// Wand of inferno: 56 to 74 fire damage a shot, level 33. The way out of the cave is 56 steps long
/// and a creature stands on it every few tiles; 8 to 18 damage a shot cannot clear it in the budget.
const WAND_ID: u32 = 3071;
const ORDINARY_CONJURE: &str = "adori min vis";
const CONJURED_CHARGES: u64 = 10;
const XODET: &str = "oteryn:npc.xodet";
const THAIS_XODET: (u16, u16, i8) = (32398, 32222, -7);
const XODET_WANDER_RADIUS: u32 = 2;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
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
        "SEAM_EVIDENCE e2e_all scenario=C06.full status={} seconds={:.3}{}",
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
    let started = std::time::Instant::now();
    let caster = character_prep::dedicated_character(clients, "NODE_BOOT_C06_CASTER_ACCOUNT").await?;
    let (accounts, characters) = caster.replace_slot(clients, 1)?;
    let scope = SeamClients { accounts: &accounts, characters: &characters, ..*clients };
    let peer = character_prep::dedicated_character(&scope, "NODE_BOOT_C06_PEER_ACCOUNT").await?;
    let (accounts, characters) = peer.replace_slot(&scope, 0)?;
    let clients = &SeamClients { accounts: &accounts, characters: &characters, ..scope };
    // Only slots 0 and 1 hold C06 accounts; the other packet accounts are not used here.
    if clients.accounts[..2].iter().any(|account| !requires_platform_grant(account)) {
        return Err(full_row_c02::PLATFORM_ADMISSION_GAP.into());
    }
    // Both rune legs need level 15 and the healing rune needs magic level.
    // The gold is 4 platinum of the build's own gear and the 5 granted below.
    character_prep::declare_seeded("C06", "level-100-sorcerer-magic-level-4-900-gold-wand-of-inferno",
        "use both runes and clear the cave way back");
    character_prep::prepare_build(clients, 1, 100, "c16c-sorcerer").await?;
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = crate::qualification::client_world::served_walk(&bytes)?;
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
    let mut client = character_prep::connect_world_with_items(clients, 0xc6, &[(3035, 5), (WAND_ID, 1)]).await?;
    // Bare hands need up to a minute for each creature that blocks the way out of the cave.
    let wand = provisioning::item_reference(&index, WAND_ID)?;
    full_row_c02::equip(&mut client, wand, EquipmentSlot::RightHand)
        .await
        .map_err(|error| format!("step=1 item={WAND_ID} {error}"))?;
    // Xodet's pinned price is ten gold per blank rune. The second blank
    // makes the immediate repeat test cooldown rather than reagent absence.
    acquire(&mut client, world, &metadata.npcs, blank, BLANK_RUNE_ID, 2)
        .await
        .map_err(|error| format!("step=1 item={BLANK_RUNE_ID} {error}"))?;
    check(started, 1, client.last_server_sequence());

    let spell = conjure_index(&mut client)?;
    let blank_before = quantity(&client, blank)?;
    let damage_on_entry = quantity(&client, damage)?;
    let before = *client.actor_vitals().ok_or("step=2 observed=no-vitals")?;
    let definition = native_spell_book()?
        .indexed(spell)
        .ok_or("conjure absent from pinned book")?;
    let crate::spell::ManaCost::Fixed(mana_cost) = definition.mana else {
        return Err("step=conjure-exact-cost expected fixed mana".into());
    };
    if definition.soul == 0 {
        return Err("step=conjure-exact-cost expected a nonzero soul cost".into());
    }
    client.take_events();
    let cast = client.cast_spell(spell, SpellTarget::None, false).await?;
    if cast.status != CommandStatus::Accepted
        || cast.disposition != SpellCastDisposition::Cast
        || cast.actor_vitals_delta.as_ref().is_none_or(|delta| {
            delta.value.mana >= before.mana
                || Some(delta.value.mana) != before.mana.checked_sub(mana_cost)
                || Some(delta.value.soul) != before.soul.checked_sub(definition.soul)
        })
    {
        return Err(format!(
            "step=conjure-exact-cost observed={cast:?} need=Cast-and-exact-mana-and-soul"
        )
        .into());
    }
    let damage_before = damage_on_entry + CONJURED_CHARGES;
    let blank_after = blank_before.checked_sub(1).ok_or("blank rune absent")?;
    let paid = *client
        .actor_vitals()
        .ok_or("step=2 observed=no-post-cast-vitals")?;
    let refused = client.cast_spell(spell, SpellTarget::None, false).await?;
    inventory_wait(
        &mut client,
        &[(blank, blank_after), (damage, damage_before)],
    )
    .await?;
    drain_after(&mut client, refused.result_server_sequence).await?;
    if refused.disposition != SpellCastDisposition::CoolingDown
        || client
            .actor_vitals()
            .is_none_or(|v| v.mana != paid.mana || v.soul != paid.soul)
        || quantity(&client, damage)? != damage_before
        || quantity(&client, blank)? != blank_before - 1
    {
        return Err(
            format!("step=2 observed=repeat:{refused:?} need=CoolingDown-unchanged").into(),
        );
    }
    check(started, 2, refused.result_server_sequence);

    // Both runes come from the town before the hunt: a second trip through the cave to the shop
    // proves nothing more and spends the row's time.
    acquire(&mut client, world, &metadata.npcs, healing, HEAL_RUNE_ID, 2)
        .await
        .map_err(|error| format!("step=4 item={HEAL_RUNE_ID} {error}"))?;
    require_rune_eligibility(&mut client, DAMAGE_RUNE_ID, 3)?;
    travel_to_spawn(&mut client, world, &metadata.spawns, "oteryn:creature.rat")
        .await
        .map_err(|error| format!("step=3 observed=reach-rune-target:{error}"))?;
    // The way down changed floors: an aggressive rune is refused for the stairhop time.
    client
        .service_liveness(Duration::from_micros(
            oteryn_gameplay_spell_rules::cast::STAIRHOP_MICROS,
        ))
        .await?;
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
    check(started, 3, sequence);

    let healing_spell = require_rune_eligibility(&mut client, HEAL_RUNE_ID, 4)?;
    let (spell, _) = native_spell_book()?
        .source_indexed(NonZeroU32::new(healing_spell.cast_index).ok_or("zero healing spell index")?)
        .filter(|(spell, _)| matches!(spell.carrier, crate::spell::Carrier::Rune { item: HEAL_RUNE_ID, .. }))
        .ok_or("step=4 healing rune absent from pinned spell catalogue")?;
    let cooldown = spell.groups.iter().map(|group| group.cooldown_micros)
        .fold(spell.cooldown_micros, u64::max);
    // A creature that already stands beside the caster is the encounter; another spawn is a walk
    // deeper into the cave and back.
    if !creature_adjacent(&client) {
        travel_to_spawn(&mut client, world, &metadata.spawns, "oteryn:creature.rat").await?;
    }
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
    // Start the client cooldown at the confirmed cast. A clocked server
    // projection can extend the conservative estimate if it arrives.
    let mut cooldown_until = tokio::time::Instant::now() + Duration::from_micros(cooldown);
    wait_paid_effect(
        &mut client,
        healing,
        heal_before - 1,
        "step=4 self healing",
        |event| {
            if let SessionEvent::ActorCooldowns(delta) = event {
                let cooldowns = &delta.value;
                if let Some(remaining) = cooldowns.entries.iter()
                    .filter(|entry| match entry.kind {
                        oteryn_protocol_oteryn::presentation::ActorCooldownKind::Spell => entry.id == healing_spell.cast_index,
                        oteryn_protocol_oteryn::presentation::ActorCooldownKind::Group => healing_spell.cooldown_groups.contains(&entry.id),
                    })
                    .map(|entry| entry.expires_at_ms.saturating_sub(cooldowns.server_now_ms))
                    .max()
                {
                    cooldown_until = cooldown_until.max(tokio::time::Instant::now() + Duration::from_millis(remaining));
                }
            }
            // A regeneration tick is not the rune: require full health or a rune-sized gain.
            matches!(event, SessionEvent::ActorVitals(delta) if delta.value.health > damaged
                && (delta.value.health == delta.value.max_health
                    || delta.value.health - damaged >= 20))
        },
    )
    .await?;
    check(started, 4, sequence);

    // Move to a protection tile before baselining health, then use a nearby
    // passive player as the illegal target. Rat attacks cannot race the probe.
    let mut peer = super::full_e2ef4::keep_alive(
        &mut client, connect_character(clients, 0xc8, 0),
    ).await?;
    note(started, "step=5 peer-admitted");
    let peer_position = tile(peer.world_spatial().actor_position)?;
    let peer_identity = *peer.world_entities().ok_or("step=5 missing peer spatial view")?.own_identity();
    let path = rat_followup_route(world, tile(client.world_spatial().actor_position)?, |at| {
        at != peer_position && at.floor == peer_position.floor
            && at.x.abs_diff(peer_position.x).max(at.y.abs_diff(peer_position.y)) <= 1
            && world.base().tile(at.x, at.y, at.floor).is_some_and(|cell| cell.protection_zone())
    }).ok_or("step=5 no protection tile next to passive target")?;
    // Creatures in the way of this walk cost most of the row's time, so both ends are recorded.
    note(started, &format!("step=5 walk-to-protection-tile actions={}", path.len()));
    super::full_e2ef4::keep_alive(&mut peer, walk_town_actions(&mut client, world, &path)).await?;
    note(started, "step=5 walk-done");
    if let Some(remaining) = cooldown_until.checked_duration_since(tokio::time::Instant::now()) {
        if remaining > Duration::from_secs(5) {
            return Err(format!("step=5 unexpected remaining rune cooldown {remaining:?}").into());
        }
        client.service_liveness(remaining).await?;
    }
    let target = client.world_entities().and_then(|entities| {
        entities.iter().find(|entry| entry.entity.identity == peer_identity)
    }).ok_or("step=5 passive target not visible")?.entity;
    let charges = quantity(&client, healing)?;
    let before = client
        .actor_vitals()
        .ok_or("step=5 observed=no-vitals")?
        .health;
    client.take_events();
    let (illegal, sequence) = super::full_e2ef4::keep_alive(&mut peer, async {
        let outcome = use_rune(&mut client, healing, Some(target)).await?;
        drain_after(&mut client, outcome.1).await?;
        Ok(outcome)
    }).await?;
    if illegal != oteryn_protocol_oteryn::world_object::UseDisposition::TargetIllegal
        || quantity(&client, healing)? != charges
        || client.actor_vitals().is_none_or(|v| v.health != before)
    {
        return Err(format!(
            "step=5 observed=reply:{illegal:?}/charges:{}/health:{} need=TargetIllegal-and-unchanged-3152-charges-and-health",
            quantity(&client, healing)?,
            client.actor_vitals().map_or(0, |v| v.health)
        )
        .into());
    }
    check(started, 5, sequence);
    super::full_e2ef4::keep_alive(&mut client, logout(&mut peer)).await?;

    let old = client.join_snapshot().game_session_id;
    logout(&mut client).await?;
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
    check(started, 6, fresh.last_server_sequence());
    logout(&mut fresh).await
}

fn conjure_index(client: &mut DevClientSession) -> TestResult<NonZeroU32> {
    let catalogue = client
        .session_mut()
        .spell_catalog()?
        .ok_or("step=2 observed=no-spell-catalog")?;
    // The level-100 Sorcerer must use the ordinary soul-cost conjure.
    catalogue
        .entries
        .iter()
        .find(|entry| {
            entry.words == ORDINARY_CONJURE && entry.available && entry.rune_item.is_none()
        })
        .and_then(|entry| NonZeroU32::new(entry.cast_index))
        .ok_or_else(|| format!("step=conjure-exact-cost need={ORDINARY_CONJURE}").into())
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
    Ok(client
        .inventory()
        .ok_or("inventory absent")?
        .entries
        .iter()
        .filter(|e| e.item_definition_ref == reference)
        .map(|e| u64::from(e.count.get()))
        .sum())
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
fn creature_adjacent(client: &DevClientSession) -> bool {
    let here = client.world_spatial().actor_position;
    client.world_entities().is_some_and(|entities| {
        entities.iter().any(|entry| {
            entry.kind == oteryn_dev_client::EntityKind::Creature
                && entry.position.floor == here.floor
                && entry
                    .position
                    .x
                    .abs_diff(here.x)
                    .max(entry.position.y.abs_diff(here.y))
                    <= 1
        })
    })
}

fn check(started: std::time::Instant, step: usize, sequence: u64) {
    evidence(&format!(
        "C06_CHECK step={step} PASS server_sequence={sequence} elapsed_ms={}",
        started.elapsed().as_millis()
    ));
}

fn note(started: std::time::Instant, what: &str) {
    evidence(&format!(
        "C06_TIME {what} elapsed_ms={}",
        started.elapsed().as_millis()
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

async fn acquire(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    reference: NonZeroU32,
    item_id: u32,
    units: u32,
) -> TestResult<u64> {
    use oteryn_dev_client::client_runtime::npc_shop;
    use oteryn_protocol_oteryn::npc_service as wire;
    let trades: serde_json::Value = crate::qualification::authored_trade_catalogue()?;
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
    let eligible_placement = |placement: &oteryn_world_bundle::npc::Placement| {
        item_id != BLANK_RUNE_ID
            || (placement.x, placement.y, placement.floor) == THAIS_XODET
    };
    let candidates: Vec<_> = npcs
        .npcs
        .iter()
        .filter(|npc| {
            sellers.contains(&npc.key)
                && (item_id != BLANK_RUNE_ID || npc.key == XODET)
                && npc.placements.iter().any(eligible_placement)
        })
        .collect();
    let placed = candidates.len();
    let (npc, path) = town_actions::nearest_town_goal(world, here, |at| {
        candidates.iter().copied().find(|n| {
            let wander = if n.key == XODET {
                XODET_WANDER_RADIUS
            } else {
                0
            };
            let approach = wire::TALK_RANGE_TILES - wander;
            n.placements.iter().any(|p| {
                eligible_placement(p)
                    && p.floor == at.floor
                    && u32::from(at.x.abs_diff(p.x).max(at.y.abs_diff(p.y))) <= approach
            })
        })
    })
        .ok_or_else(|| seller_gap(item_id, sellers.len(), placed))?;
    walk_town_actions(client, world, &path).await?;
    let position = client.world_spatial().actor_position;
    let actor = client
        .world_entities()
        .and_then(|entities| {
            let mut candidates = entities.iter().filter(|entry| {
                entry.kind == oteryn_dev_client::EntityKind::Npc
                    && entry.position.floor == position.floor
                    && entry
                        .position
                        .x
                        .abs_diff(position.x)
                        .max(entry.position.y.abs_diff(position.y))
                        <= wire::TALK_RANGE_TILES
                    && npc.placements.iter().any(|p| {
                        let distance = entry
                            .position
                            .x
                            .abs_diff(i32::from(p.x))
                            .max(entry.position.y.abs_diff(i32::from(p.y)));
                        eligible_placement(p) && position.floor == -i16::from(p.floor)
                            && if npc.key == XODET {
                                distance <= XODET_WANDER_RADIUS
                                    && entry.display_name.is_none_or(|name| {
                                        name.as_str().is_ok_and(|name| name == "Xodet")
                                    })
                            } else {
                                distance == 0
                            }
                    })
            });
            let entry = candidates.next()?;
            candidates.next().is_none().then_some(entry.entity)
        })
        .ok_or_else(|| {
            format!(
                "need=unique-visible-vendor-within-talk-range;seller={}",
                npc.key
            )
        })?;
    for text in ["hi", "trade"] {
        let reply = npc_shop::talk(
            client.session_mut(),
            &wire::NpcTalkIntent {
                npc_actor: actor,
                text: text.into(),
            },
        )
        .await?;
        if reply != wire::NpcIntentDisposition::Ok {
            return Err(format!("observed=talk-{text}:{reply:?}").into());
        }
    }
    let delta = client
        .session_mut()
        .read_gated_delta(wire::STATE_DOMAIN_NPC_TRADE_WINDOW, 1)
        .await?;
    let window = qualification_npc_trade_window(&delta.payload, client.selected_capabilities())
        .map_err(|e| format!("trade window: {e:?}"))?;
    let (i, offer) = window
        .offers
        .iter()
        .enumerate()
        .find(|(_, o)| {
            o.side == wire::NpcTradeSide::Buy && o.item_definition_ref == reference.get()
        })
        .ok_or_else(|| format!("observed=item-{item_id}-not-offered"))?;
    let before = quantity(client, reference)?;
    client.take_events();
    let reply = npc_shop::buy(
        client.session_mut(),
        &wire::NpcTradeIntent {
            npc_actor: actor,
            catalogue_revision: window.open.ok_or("trade closed")?.1,
            offer_index: u32::try_from(i)?,
            side: offer.side,
            quantity: units,
            expected_unit_price: offer.unit_price,
        },
    )
    .await?;
    if reply != wire::NpcIntentDisposition::Ok {
        return Err(format!("observed=buy-{item_id}:{reply:?} need=earned-player-funds").into());
    }
    inventory_count(
        client,
        reference,
        before + u64::from(units) * u64::from(offer.count),
    )
    .await
}

pub(super) async fn use_rune(
    client: &mut DevClientSession,
    reference: NonZeroU32,
    entity: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
) -> TestResult<(oteryn_protocol_oteryn::world_object::UseDisposition, u64)> {
    use oteryn_protocol_oteryn::world_object as wire;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let (reply, disposition) = loop {
        let payload = wire::encode_item_use_intent(&wire::UseIntent {
            target: wire::UseTarget::Item(handle(client, reference)?),
            use_with: entity,
            use_with_map_item: None,
            use_with_position: None,
        })
        .map_err(|e| format!("rune encode: {e:?}"))?;
        let reply = client.session_mut().world_context_use(&payload).await?;
        // A busy server refuses the USE without spending the rune: press it again, as a player
        // does. Any other refusal is returned as it came.
        if character_prep::is_busy_refusal(reply.status, &reply.payload) {
            if tokio::time::Instant::now() >= deadline {
                return Err(format!("rune USE still busy after 10 s: {reply:?}").into());
            }
            evidence("C06_RUNE busy use repeated");
            client.service_liveness(Duration::from_millis(500)).await?;
            continue;
        }
        let (payload, _) =
            oteryn_protocol_oteryn::refusal_detail::split_refusal_detail(&reply.payload)
                .map_err(|e| format!("rune refusal: {e:?}"))?;
        let disposition =
            wire::decode_use_result(payload).map_err(|e| format!("rune result: {e:?}"))?;
        break (reply, disposition);
    };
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
    client.take_events();
    Ok(())
}
async fn inventory_count(client: &mut DevClientSession, r: NonZeroU32, n: u64) -> TestResult<u64> {
    inventory_wait(client, &[(r, n)]).await
}
async fn inventory_wait(
    client: &mut DevClientSession,
    expected: &[(NonZeroU32, u64)],
) -> TestResult<u64> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut sequence = None;
    loop {
        for event in client.take_events() {
            if let SessionEvent::Inventory(delta) = event {
                sequence = Some(delta.server_sequence);
            }
        }
        if let Some(sequence) = sequence {
            let mut matched = true;
            for &(item, count) in expected {
                matched &= quantity(client, item)? == count;
            }
            if matched {
                return Ok(sequence);
            }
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

async fn logout(client: &mut DevClientSession) -> TestResult {
    let d = tokio::time::Instant::now() + Duration::from_secs(75);
    loop {
        let r = client.session_mut().logout().await?;
        if r.result == Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
            return Ok(());
        }
        if tokio::time::Instant::now() >= d {
            return Err(format!("logout observed={:?}", r.result).into());
        }
        client.service_liveness(Duration::from_millis(250)).await?;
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
