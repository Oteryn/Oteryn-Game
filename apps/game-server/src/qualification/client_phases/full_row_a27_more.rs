//! A27 part 1. Separate accounts keep a failed shrine or hunt from blocking the other fixtures.
use super::*;
use imb::{ImbuementAction as Action, ImbuementResult as ResultCode};
use oteryn_dev_client::{EntityKind, EntityRef};
use oteryn_protocol_oteryn::{
    container_tree as tree, imbuement as imb, inspection as inspect_wire, world_object as use_wire,
};

const ROW: &str = "A27.more";
const SWORD: u32 = 3271;
const MATERIAL: u32 = 11444;
const CONVERTER: u32 = 23722;

pub(super) async fn run(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some((accounts, characters)) = steps
        .check(
            "more-characters",
            45,
            prep::dedicated_slots(
                clients,
                &[
                    (1, "NODE_BOOT_C08_ACCOUNT"),
                    (0, "NODE_BOOT_M11A_CLIENT_ACCOUNT"),
                ],
            ),
        )
        .await
    else {
        return;
    };
    let scope = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    prep::declare_seeded(
        ROW,
        "gold converter, coins, traditional sai, torch, bag, ring and arrows",
        "exercise charges, duration and hotkey selection",
    );
    if let Some(mut c) = steps
        .check(
            "tools",
            90,
            prep::connect_world_with_items(
                scope,
                0xab,
                &[
                    (BAG, 1),
                    (2920, 1),
                    (2926, 1),
                    (3007, 1),
                    (3035, 2),
                    (3447, 3),
                    (10389, 1),
                    (CONVERTER, 1),
                ],
            ),
        )
        .await
    {
        tools(steps, &mut c).await;
        steps
            .check("tools-logout", 30, harness_support::seed_logout(&mut c))
            .await;
    }
    Box::pin(shrine(steps, clients)).await;
    Box::pin(stashed(steps, clients)).await;
    Box::pin(forge_steps(steps, clients)).await;
    Box::pin(hunt(steps, scope)).await;
    Box::pin(ledge(steps, clients)).await;
    Box::pin(reading(steps, clients)).await;
    Box::pin(large_offer(steps, clients)).await;
}

pub(super) async fn inspect(
    c: &mut Client,
    id: u32,
    catalogue: bool,
    label: &str,
    value: &str,
) -> TestResult {
    let request = if catalogue {
        inspect_wire::Request::Catalogue(key(id)?.get())
    } else {
        inspect_wire::Request::Item(held(c, id)?)
    };
    let payload = inspect_wire::encode_request(request)
        .map_err(|e| format!("inspect {id} expected request, seen {e:?}"))?;
    let mut seen = Seen::start(c);
    let reply = prep::command_unless_busy(
        c,
        inspect_wire::CAPABILITY_INSPECTION_V1,
        inspect_wire::COMMAND_TYPE_INSPECTION,
        &payload,
    )
    .await?;
    seen.watch(c, PAUSE).await?;
    let data = inspect_wire::decode_reply(&reply.payload).map_err(|e| {
        format!(
            "inspect {id} expected {label}={value}, seen {:?} {e:?}",
            reply.status
        )
    })?;
    let definition = key(id)?.get();
    require(
        reply.status == CommandStatus::Accepted
            && data.status == 1
            && data.items.iter().any(|item| {
                item.definition_ref == definition
                    && item
                        .attributes
                        .iter()
                        .any(|(k, v)| k == label && v == value)
            }),
        (id, "expected", label, value, data, seen),
    )
}

async fn tools(steps: &mut Steps, c: &mut Client) {
    steps
        .check(
            "elemental-bond",
            20,
            look(c, 10389, "Elemental Bond: Physical"),
        )
        .await;
    steps
        .check("convert-platinum", 20, async {
            let payload = use_wire::encode_item_use_intent(&use_wire::UseIntent {
                target: use_wire::UseTarget::Item(held(c, CONVERTER)?),
                use_with: None,
                use_with_map_item: Some(use_wire::MapUseTarget::Item(held(c, 3035)?)),
                use_with_position: None,
            })
            .map_err(|e| format!("convert platinum encode {e:?}"))?;
            let gold = key(3031)?;
            let platinum = key(3035)?;
            let before = (full_e2ef7::units(c, platinum), full_e2ef7::units(c, gold));
            let mut seen = Seen::start(c);
            let reply = prep::use_payload_unless_busy(c, &payload).await?;
            seen.watch(c, PAUSE).await?;
            let after = (full_e2ef7::units(c, platinum), full_e2ef7::units(c, gold));
            require(
                reply.status == CommandStatus::Accepted
                    && after.0 + 1 == before.0
                    && after.1 == before.1 + 100,
                ("expected -1 platinum +100 gold", before, after, reply, seen),
            )
        })
        .await;
    steps
        .check(
            "converter-look",
            20,
            look(
                c,
                CONVERTER,
                "You see a gold converter that has 499 charges left.",
            ),
        )
        .await;
    steps
        .check(
            "converter-inspect",
            20,
            inspect(c, CONVERTER, false, "Charges", "499/499"),
        )
        .await;
    steps
        .check("ammo-no-quiver", 20, async {
            let before = c
                .inventory()
                .cloned()
                .ok_or("expected ammo inventory, seen none")?;
            let mut seen = Seen::start(c);
            let (reply, _, _) = prep::equip_unless_busy(c, key(3447)?).await?;
            seen.watch(c, PAUSE).await?;
            require(
                reply.outcome == Outcome::SlotMismatch && c.inventory() == Some(&before),
                (
                    "expected SlotMismatch and unchanged arrows without quiver",
                    before,
                    c.inventory(),
                    reply.outcome,
                    seen,
                ),
            )
        })
        .await;
    for (name, from, to) in [
        ("light", 2920, 2921),
        ("pause", 2921, 2920),
        ("relight", 2920, 2921),
    ] {
        steps
            .check(name, 22, async {
                let mut seen = Seen::start(c);
                let result = full_row_a04::torch_transition(c, from, to).await;
                seen.watch(c, PAUSE).await?;
                require(
                    result.is_ok(),
                    ("torch expected", from, to, result, c.inventory(), seen),
                )
            })
            .await;
    }
    steps
        .check("spent-torch", 20, async {
            let h = held(c, 2926)?;
            let mut seen = Seen::start(c);
            let (_, d, _) = prep::use_item_unless_busy(c, h, Duration::from_secs(15)).await?;
            seen.watch(c, PAUSE).await?;
            require(
                d != use_wire::UseDisposition::Committed && held(c, 2926)? == h,
                ("expected spent 2926 unchanged", h, d, c.inventory(), seen),
            )
        })
        .await;
    steps.check("nest-ring", 20, nest(c, 3007)).await;
    steps
        .check(
            "hotkey-nested",
            20,
            hotkey(c, 3007, Slot::Ring, Some(3007), 0),
        )
        .await;
    steps.check("up-to-pack", 20, up(c)).await;
    steps.check("browse-slot", 20, browse(c, true)).await;
    for (name, index) in [("browse-misaligned", 1), ("browse-end", 30)] {
        steps.check(name, 20, seek(c, index)).await;
    }
    steps.check("browse-toggle", 20, browse(c, false)).await;
    steps
        .check("self-offer", 20, async {
            let own = full_row_a07::own_actor(c)?;
            refuse_trade(c, own, "Sorry, not possible.").await
        })
        .await;
}

async fn nest(c: &mut Client, id: u32) -> TestResult {
    let bag = held(c, BAG)?;
    let mut seen = Seen::start(c);
    let view = full_e2ef3::e2ei_a::open_container(c, bag).await?;
    seen.watch(c, PAUSE).await?;
    require(view.entries.is_empty(), ("expected empty bag", view, &seen))?;
    let intent = ItemMoveIntent {
        source: held(c, id)?,
        destination: To::Container(bag, None),
    };
    let (reply, _, _) = prep::move_item_unless_busy(c, &intent).await?;
    seen.watch(c, PAUSE).await?;
    let k = key(id)?;
    let entries = nested(c)?;
    require(
        reply.outcome == Outcome::Moved
            && matches!(entries.as_slice(),[e] if e.item_definition_ref==k && e.count.get()==1),
        ("expected one nested", id, reply.outcome, entries, seen),
    )
}

async fn up(c: &mut Client) -> TestResult {
    let bag = held(c, BAG)?;
    let parent = c
        .inventory()
        .and_then(|v| v.main_backpack)
        .ok_or("expected worn pack, none")?
        .handle;
    let id = c
        .session_mut()
        .container_views()
        .and_then(|v| v.views.iter().find(|x| x.container_handle == bag))
        .ok_or("expected open bag, none")?
        .view_id;
    let mut seen = Seen::start(c);
    let reply = c
        .session_mut()
        .container_view(tree::ContainerViewIntent::Up { view_id: id })
        .await?;
    seen.watch(c, PAUSE).await?;
    let views = c.session_mut().container_views();
    require(
        reply == Some(tree::ContainerViewOutcome::Opened)
            && views.is_some_and(|v| {
                v.views.iter().any(|x| {
                    x.view_id == id
                        && x.container_handle == parent
                        && x.entries.iter().any(|e| e.handle == bag)
                })
            }),
        ("expected parent", parent, id, reply, views, seen),
    )
}

async fn browse(c: &mut Client, open: bool) -> TestResult {
    use oteryn_protocol_oteryn::browse_field as wire;
    let p = c.world_spatial().actor_position;
    let position = WorldTilePosition {
        x: p.x,
        y: p.y,
        floor: p.floor,
    };
    let id = u8::try_from(15 - (p.x % 3) * 3 - p.y % 3)?;
    let payload = wire::encode_browse_field_intent(&wire::BrowseFieldIntent::Open { position })
        .map_err(|e| format!("browse {position:?} encode {e:?}"))?;
    let mut seen = Seen::start(c);
    let reply = prep::command_unless_busy(
        c,
        wire::CAPABILITY_BROWSE_FIELD_V1,
        wire::COMMAND_TYPE_BROWSE_FIELD_INTENT,
        &payload,
    )
    .await?;
    seen.watch(c, PAUSE).await?;
    let views = c.session_mut().container_views();
    let expected = if open {
        tree::ContainerViewOutcome::Opened
    } else {
        tree::ContainerViewOutcome::Closed
    };
    let present = views.is_some_and(|v| {
        v.views
            .iter()
            .any(|x| x.view_id == id && x.browse.is_some_and(|b| b.position == position))
    });
    require(
        reply.status == CommandStatus::Accepted
            && tree::decode_container_view_result(&reply.payload).ok() == Some(expected)
            && present == open,
        ("expected browse", id, expected, reply, views, seen),
    )
}

async fn refuse_trade(c: &mut Client, partner: EntityRef, text: &str) -> TestResult {
    let item = held(c, BAG)?.get();
    refuse_item(c, partner, item, text).await
}

async fn refuse_item(c: &mut Client, partner: EntityRef, item: u64, text: &str) -> TestResult {
    let payload = trade::encode_intent(trade::Intent::Offer { partner, item })
        .map_err(|e| format!("offer {item} encode {e:?}"))?;
    let mut seen = Seen::start(c);
    let reply = prep::command_unless_busy(
        c,
        trade::CAPABILITY_PLAYER_TRADE_V1,
        trade::COMMAND_TYPE_PLAYER_TRADE_INTENT,
        &payload,
    )
    .await?;
    let code = trade::decode_result(&reply.payload);
    if let Ok(result) = &code {
        seen.answered(result.message());
    }
    seen.watch(c, PAUSE).await?;
    if let Some(state) = c.session_mut().player_trade_state() {
        seen.answered(state.message);
    }
    require(
        code.is_ok_and(|r| r != trade::ResultCode::Offered)
            && seen.missing(&[Cue::Text(text.into())]).is_empty(),
        ("expected trade refusal", partner, text, reply, seen),
    )
}

async fn station(scope: &SeamClients<'_>, items: &[(u32, u32)], forge: bool) -> TestResult<Client> {
    let world = terrain(scope)?;
    let mut c = connect_world(scope, 0xa1).await?;
    let here = tile(c.world_spatial().actor_position)?;
    let grant = prep::grant_items(&c, items).await;
    harness_support::seed_logout(&mut c).await?;
    grant?;
    wait_character_released(scope, 1).await?;
    let positions = if forge {
        use oteryn_protocol_oteryn::forge_world_open::FORGE_ITEM_TYPE_IDS;
        let mut result = std::collections::BTreeSet::new();
        let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
        oteryn_world_bundle::bundle::visit(&bytes, |manifest, sector| {
            for t in sector.tiles {
                if t.items.iter().filter(|i| i.depth == 0).any(|i| {
                    manifest
                        .palette
                        .get(i.palette as usize)
                        .and_then(|entry| crate::map::palette_appearance(&entry.key))
                        .is_some_and(|id| FORGE_ITEM_TYPE_IDS.contains(&id))
                }) {
                    result.insert(TilePos {
                        x: t.x,
                        y: t.y,
                        floor: sector.floor,
                    });
                }
            }
            Ok(())
        })?;
        result
    } else {
        prep::seed_quest_track(
            scope,
            1,
            "oteryn:quest.forgotten_knowledge_quest",
            "oteryn:quest-progress/quest/u11_02/forgotten_knowledge/tomes",
            1,
        )
        .await?;
        full_e2ef7::shrine_positions()?
    };
    let (_, at) = client_row_m05::nearest_public_door(world, here, positions.into_iter(), |p| *p)
        .ok_or("expected accessible station, none")?;
    full_row_e06::deposit_bank_gold(scope, 1, ROW, 100_000).await?;
    prep::place_released_character(scope, 1, ROW, at, "stand at the public workstation").await?;
    connect_world(scope, 0xa2).await
}

async fn shrine(steps: &mut Steps, clients: &SeamClients<'_>) {
    prep::declare_seeded(
        ROW,
        "Forgotten Knowledge tomes, shrine position, sword, bag, bank gold, platinum and Strike ingredients",
        "apply and clear a worn imbuement at a shrine",
    );
    let Some((accounts, characters)) = steps
        .check(
            "shrine-character",
            30,
            prep::dedicated_slots(clients, &[(1, "NODE_BOOT_P02_ACCOUNT")]),
        )
        .await
    else {
        return;
    };
    let scope = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let Some(mut c) = steps
        .check(
            "shrine",
            120,
            station(
                scope,
                &[(BAG, 1), (3035, 5), (3264, 1), (SWORD, 1), (MATERIAL, 40)],
                false,
            ),
        )
        .await
    else {
        return;
    };
    steps
        .check(
            "sword-description",
            20,
            look(&mut c, SWORD, "It can be enchanted with an element."),
        )
        .await;
    for (name, tier, gold) in [
        ("basic", 1, 7500),
        ("intricate", 2, 60000),
        ("powerful", 3, 250000),
    ] {
        steps
            .check(name, 20, async {
                let h = held(&c, SWORD)?;
                let w = window(&mut c, h).await?;
                require(
                    w.offers
                        .iter()
                        .any(|o| o.family == 1 && o.tier == tier && o.gold == gold),
                    ("expected Strike fee", tier, gold, w),
                )
            })
            .await;
    }
    steps
        .check("shrine-nested", 25, async {
            nest(&mut c, 3264).await?;
            let entries = nested(&mut c)?;
            let item = entries.first().ok_or("expected nested sword, seen none")?;
            let w = window(&mut c, item.handle).await?;
            require(
                w.slot_count == 2 && w.offers.iter().any(|o| o.family == 1 && o.tier == 1),
                ("expected two nested sword slots and Basic Strike", w),
            )
        })
        .await;
    steps
        .check("wear-sword", 20, async {
            let mut seen = Seen::start(&mut c);
            let (reply, _, _) = prep::equip_unless_busy(&mut c, key(SWORD)?).await?;
            seen.watch(&mut c, PAUSE).await?;
            require(
                reply.outcome == Outcome::Moved && worn_sword(&c).is_ok(),
                (
                    "expected worn spike sword",
                    reply.outcome,
                    c.inventory(),
                    seen,
                ),
            )
        })
        .await;
    steps
        .check("imbue-worn", 30, async {
            let h = worn_sword(&c)?;
            let index = strike_index(&window(&mut c, h).await?)?;
            let before = resources(&mut c).await?;
            let reply = imbue(
                &mut c,
                h,
                Action::Apply {
                    slot: 0,
                    imbuement: index,
                },
            )
            .await?;
            let after = resources(&mut c).await?;
            require(
                reply.result == ResultCode::Ok
                    && after.0 + 7500 == before.0
                    && after.1 + 20 == before.1,
                (
                    "worn Strike expected -7500 gold and -20 materials",
                    before,
                    after,
                    reply,
                ),
            )
        })
        .await;
    steps
        .check("strike-effect", 20, async {
            use oteryn_protocol_oteryn::cyclopedia_character::{CharacterTab, combat::CombatStat};
            let page = full_row_c03::tab(&mut c, CharacterTab::Offence).await?;
            let values = (
                page.get(CombatStat::CriticalChanceImbuement),
                page.get(CombatStat::CriticalDamageImbuement),
            );
            require(
                values == (Some(50_000), Some(50_000)),
                (
                    "expected Basic Strike chance and damage 50000 ppm each",
                    values,
                ),
            )
        })
        .await;
    steps
        .check("strike-duration", 20, async {
            let h = worn_sword(&c)?;
            let w = window(&mut c, h).await?;
            require(
                w.applied
                    == [imb::AppliedImbuement {
                        slot: 0,
                        family: 1,
                        tier: 1,
                        remaining_ms: 72_000_000,
                    }],
                ("expected fresh Basic Strike slot 0, 72000000 ms", w),
            )
        })
        .await;
    for (name, slot, expected) in [
        ("occupied", 0, ResultCode::SlotOccupied),
        ("duplicate", 1, ResultCode::NotAllowed),
    ] {
        steps
            .check(name, 25, async {
                let h = worn_sword(&c)?;
                let w = window(&mut c, h).await?;
                let index = strike_index(&w)?;
                let before = resources(&mut c).await?;
                let r = imbue(
                    &mut c,
                    h,
                    Action::Apply {
                        slot,
                        imbuement: index,
                    },
                )
                .await?;
                let after = resources(&mut c).await?;
                let current = window(&mut c, h).await?;
                require(
                    r.result == expected
                        && before == after
                        && w.applied == current.applied
                        && !w.applied.is_empty(),
                    (
                        "expected refusal unchanged",
                        expected,
                        r,
                        before,
                        after,
                        w,
                        current,
                    ),
                )
            })
            .await;
    }
    for (name, slot, result, fee) in [
        ("clear-empty", 1, ResultCode::NotAllowed, 0),
        ("clear-strike", 0, ResultCode::Ok, 15000),
    ] {
        steps
            .check(name, 25, async {
                let h = worn_sword(&c)?;
                let before = resources(&mut c).await?;
                let w = window(&mut c, h).await?;
                let r = imbue(&mut c, h, Action::Clear { slot }).await?;
                let after = resources(&mut c).await?;
                let current = window(&mut c, h).await?;
                require(
                    w.clear_gold == 15000
                        && r.result == result
                        && before.0 == after.0 + fee
                        && before.1 == after.1
                        && if fee == 0 {
                            w.applied == current.applied
                        } else {
                            !w.applied.is_empty() && current.applied.is_empty()
                        },
                    (
                        "expected clear slot/result/cost",
                        slot,
                        result,
                        fee,
                        before,
                        after,
                        r,
                        w,
                        current,
                    ),
                )
            })
            .await;
    }
    steps
        .check("shrine-logout", 30, harness_support::seed_logout(&mut c))
        .await;
}

fn worn_sword(c: &Client) -> TestResult<ItemHandle> {
    let k = key(SWORD)?;
    c.inventory()
        .and_then(|v| v.equipment.iter().find(|e| e.item.item_definition_ref == k))
        .map(|e| e.item.handle)
        .ok_or_else(|| format!("expected worn spike sword, seen {:?}", c.inventory()).into())
}
fn strike_index(w: &imb::ImbuementWindow) -> TestResult<u8> {
    Ok(u8::try_from(
        w.offers
            .iter()
            .position(|o| o.family == 1 && o.tier == 1)
            .ok_or_else(|| format!("expected Basic Strike, seen {w:?}"))?,
    )?)
}
async fn resources(c: &mut Client) -> TestResult<(u64, u64)> {
    Ok((
        full_e2ef7::player_gold(c).await?,
        full_e2ef7::units(c, key(MATERIAL)?),
    ))
}
async fn window(c: &mut Client, h: ItemHandle) -> TestResult<imb::ImbuementWindow> {
    let reply = imbue(c, h, Action::Query).await?;
    reply
        .window
        .ok_or_else(|| format!("expected shrine window for {h}, seen {:?}", reply.result).into())
}
async fn imbue(
    c: &mut Client,
    item: ItemHandle,
    action: Action,
) -> TestResult<imb::ImbuementReply> {
    let request = imb::ImbuementRequest { item, action };
    let bytes = imb::encode_imbuement_request(&request)
        .map_err(|e| format!("expected {request:?}, encode {e:?}"))?;
    let mut seen = Seen::start(c);
    let reply = prep::command_unless_busy(
        c,
        imb::CAPABILITY_IMBUE_V1,
        imb::COMMAND_TYPE_IMBUEMENT,
        &bytes,
    )
    .await?;
    seen.watch(c, PAUSE).await?;
    let success = c
        .selected_capabilities()
        .contains(&imb::CAPABILITY_IMBUEMENT_SUCCESS_CHANCE_V1);
    oteryn_dev_client::client_runtime::imbue::decode_reply(&request, &reply, success)
        .map_err(|e| format!("expected {request:?} reply, seen {e:?} {reply:?} {seen:?}"))?
        .reply
        .ok_or_else(|| format!("expected {request:?} reply, seen {reply:?} {seen:?}").into())
}

async fn hunt(steps: &mut Steps, scope: &SeamClients<'_>) {
    prep::declare_seeded(
        ROW,
        "level 100 knight, mountain troll and ungrouped witness",
        "the witness must try opening fresh loot during the owner's window",
    );
    let Some((world, mut hunter, mut witness)) = steps
        .check("hunters", 110, async {
            let world = terrain(scope)?;
            prep::prepare_build(scope, 1, 100, "knight").await?;
            let mut hunter = connect_world(scope, 0xad).await?;
            let witness =
                full_e2ef4::keep_alive(&mut hunter, connect_character(scope, 0xae, 0)).await?;
            Ok((world, hunter, witness))
        })
        .await
    else {
        return;
    };
    steps
        .check("trade-distance", 45, async {
            let here = tile(hunter.world_spatial().actor_position)?;
            let path = route(world, tile(witness.world_spatial().actor_position)?, |p| {
                p.floor == here.floor && p.x.abs_diff(here.x).max(p.y.abs_diff(here.y)) == 3
            })
            .ok_or("expected a tile three steps away, none")?;
            full_e2ef4::keep_alive(&mut hunter, walk(&mut witness, world, &path)).await?;
            let partner = full_row_a07::own_actor(&witness)?;
            let msg = format!(
                "{} tells you to move closer.",
                full_row_a07::own_name(&witness)?
            );
            full_e2ef4::keep_alive(&mut witness, refuse_trade(&mut hunter, partner, &msg)).await
        })
        .await;
    if let Some(corpse) = steps
        .check("troll-corpse", 105, kill(&mut hunter, &mut witness, world))
        .await
    {
        steps
            .check(
                "corpse-stranger",
                22,
                full_e2ef4::keep_alive(&mut hunter, open_loot(&mut witness, corpse, false)),
            )
            .await;
        steps
            .check(
                "corpse-owner",
                22,
                full_e2ef4::keep_alive(&mut witness, open_loot(&mut hunter, corpse, true)),
            )
            .await;
        let offer = steps
            .check("trade-corpse", 25, async {
                let partner = full_row_a07::own_actor(&witness)?;
                let coin = key(3031)?;
                let item = hunter
                    .open_container()
                    .and_then(|v| v.entries.iter().find(|e| e.item_definition_ref == coin))
                    .ok_or("expected gold in open troll, none")?
                    .handle
                    .get();
                full_e2ef4::keep_alive(
                    &mut witness,
                    trade_command(
                        &mut hunter,
                        trade::Intent::Offer { partner, item },
                        trade::ResultCode::Offered,
                    ),
                )
                .await
            })
            .await;
        if offer.is_some() {
            steps
                .check(
                    "cancel-loot",
                    20,
                    full_e2ef4::keep_alive(
                        &mut witness,
                        trade_command(
                            &mut hunter,
                            trade::Intent::Cancel,
                            trade::ResultCode::Cancelled,
                        ),
                    ),
                )
                .await;
        }
    }
    steps
        .check(
            "witness-leave",
            50,
            full_e2ef4::keep_alive(
                &mut hunter,
                full_row_s15b::retreat_to_protection_zone(&mut witness, world),
            ),
        )
        .await;
    steps
        .check(
            "witness-logout",
            30,
            full_e2ef4::keep_alive(&mut hunter, harness_support::seed_logout(&mut witness)),
        )
        .await;
    steps
        .check(
            "hunter-leave",
            50,
            full_row_s15b::retreat_to_protection_zone(&mut hunter, world),
        )
        .await;
    steps
        .check("hunter-logout", 100, async {
            let mut seen = Seen::start(&mut hunter);
            seen.watch(&mut hunter, Duration::from_secs(61)).await?;
            harness_support::seed_logout(&mut hunter).await
        })
        .await;
}

async fn kill(h: &mut Client, w: &mut Client, world: &BundleWorld) -> TestResult<EntityRef> {
    use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
    let target = full_e2ef4::keep_alive(
        w,
        full_row_p05::spawn_beside(h, world, "oteryn:creature.mountain_troll", ROW),
    )
    .await?;
    let at = tile(target.position)?;
    full_e2ef4::keep_alive(h, full_row_a17::walk_beside(w, world, at)).await?;
    let previous: Vec<_> = h
        .world_entities()
        .into_iter()
        .flat_map(|v| v.iter())
        .filter(|e| e.kind == EntityKind::Corpse)
        .map(|e| e.entity)
        .collect();
    let mut seen = Seen::start(h);
    let reply = h.session_mut().attack_target(Some(&target.entity)).await?;
    require(
        reply.disposition == AttackIntentDisposition::Ok,
        ("expected accepted troll attack", reply),
    )?;
    let mut last = target.position;
    let end = tokio::time::Instant::now() + Duration::from_secs(35);
    while tokio::time::Instant::now() < end {
        seen.watch(h, Duration::from_millis(50)).await?;
        w.service_liveness(Duration::from_millis(50)).await?;
        let corpse = h.world_entities().and_then(|v| {
            if let Some(t) = v.get(&target.entity) {
                last = t.position;
                return None;
            }
            v.iter()
                .find(|e| {
                    e.kind == EntityKind::Corpse
                        && e.position == last
                        && !previous.contains(&e.entity)
                })
                .map(|body| body.entity)
        });
        if let Some(id) = corpse {
            let pos = tile(last)?;
            if !full_row_a17::within(tile(w.world_spatial().actor_position)?, pos, 1) {
                full_e2ef4::keep_alive(h, full_row_a17::walk_beside(w, world, pos)).await?;
            }
            return Ok(id);
        }
    }
    Err(format!("expected fresh troll corpse at {last:?}, seen {seen:?}").into())
}

async fn open_loot(c: &mut Client, id: EntityRef, owner: bool) -> TestResult {
    let handle = prep::await_state(c, "new mountain troll corpse", |c, _| {
        full_row_p05::corpse_handle(c.world_entities()?.get(&id)?.detail)
    })
    .await?;
    let mut seen = Seen::start(c);
    let (reply, d, _) = prep::use_item_unless_busy(c, handle, Duration::from_secs(15)).await?;
    seen.watch(c, PAUSE).await?;
    let opened = c
        .open_container()
        .is_some_and(|v| v.container_handle == Some(handle));
    if owner {
        require(
            opened && d == use_wire::UseDisposition::Committed,
            ("expected owner open", id, opened, d, reply, seen),
        )
    } else {
        let message = "You are not the owner.";
        require(
            !opened
                && d != use_wire::UseDisposition::Committed
                && seen.missing(&[Cue::Text(message.into())]).is_empty(),
            ("expected closed", message, id, opened, d, reply, seen),
        )
    }
}

async fn forge_steps(steps: &mut Steps, clients: &SeamClients<'_>) {
    prep::declare_seeded(
        ROW,
        "forge position, two daggers, 50 slivers and bank gold",
        "quote each core combination, verify dust check, conversion and receipt",
    );
    let Some((accounts, characters)) = steps
        .check(
            "smith",
            30,
            prep::dedicated_slots(clients, &[(1, "NODE_BOOT_P18_ACCOUNT")]),
        )
        .await
    else {
        return;
    };
    let scope = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let Some(mut c) = steps
        .check(
            "forge",
            100,
            station(scope, &[(3267, 2), (37109, 50)], true),
        )
        .await
    else {
        return;
    };
    steps
        .check(
            "sliver-plural",
            20,
            look(&mut c, 37109, "You see 50 slivers."),
        )
        .await;
    for (name, boost, protect, cores, chance) in [
        ("plain", false, false, 0, 50),
        ("boost", true, false, 1, 65),
        ("protect", false, true, 1, 50),
        ("both-cores", true, true, 2, 65),
    ] {
        steps.check(name,20,async{
 let (first,second)=daggers(&c)?;
 let selection=forge::Selection::Pair{operation:Operation::Fusion,first,second,boost,protect};
 let request=forge::Request{nonce:1,selection}.encode().ok_or("expected canonical fusion request")?;
 let mut seen=Seen::start(&mut c);
 let reply=prep::command_unless_busy(&mut c,forge::CAPABILITY_FORGE_PREVIEW_V1,forge::COMMAND_TYPE_FORGE_PREVIEW,&request).await?;
 seen.watch(&mut c,PAUSE).await?;
 let result=forge::Reply::decode(&reply.payload);
 let expected=forge::Cost{gold:25_000,dust:100,cores};
 require(reply.status==CommandStatus::Accepted && matches!(&result,Some(forge::Reply{nonce:1,payload:forge::Payload::Quote(q)}) if q.selection==selection && q.cost==expected && q.success_percent==chance && q.target_tier==1),("dagger expected tier 1",selection,expected,chance,reply.status,result,seen))
 }).await;
    }
    steps
        .check("no-dust", 20, async {
            let before = c.inventory().cloned();
            let gold = full_e2ef7::player_gold(&mut c).await?;
            let r = forge_action(&mut c, Operation::Fusion, 1).await?;
            require(
                r["applied"] == false
                    && c.inventory() == before.as_ref()
                    && full_e2ef7::player_gold(&mut c).await? == gold,
                (
                    "expected dust refusal with unchanged daggers and gold",
                    before,
                    gold,
                    r,
                    c.inventory(),
                ),
            )
        })
        .await;
    let receipt = steps
        .check("slivers-to-core", 20, async {
            let slivers = key(37109)?;
            let cores = key(37110)?;
            let before = (full_e2ef7::units(&c, slivers), full_e2ef7::units(&c, cores));
            let r = forge_action(&mut c, Operation::SliversToCores, 2).await?;
            let after = (full_e2ef7::units(&c, slivers), full_e2ef7::units(&c, cores));
            require(
                r["applied"] == true && before.0 == after.0 + 50 && after.1 == before.1 + 1,
                ("expected -50 slivers +1 core", before, after, &r),
            )?;
            Ok(r)
        })
        .await;
    steps.check("bounded-history",20,async{
 let r=forge_action(&mut c,Operation::QueryHistory,0).await?;
 require(receipt.is_some() && r.as_array().is_some_and(|entries|matches!(entries.as_slice(),[entry] if Some(&entry["receipt"])==receipt.as_ref())),("expected one conversion receipt",receipt,r))
 }).await;
    steps
        .check("smith-logout", 30, harness_support::seed_logout(&mut c))
        .await;
}

fn daggers(c: &Client) -> TestResult<(ItemHandle, ItemHandle)> {
    let k = key(3267)?;
    let mut entries = c
        .inventory()
        .ok_or("expected daggers, no inventory")?
        .entries
        .iter()
        .filter(|e| e.item_definition_ref == k);
    let first = entries.next().ok_or("expected two daggers, none")?;
    let second = entries.next().ok_or("expected two daggers, one")?;
    Ok((first.handle, second.handle))
}
async fn forge_action(
    c: &mut Client,
    operation: Operation,
    ordinal: u8,
) -> TestResult<serde_json::Value> {
    use oteryn_protocol_oteryn::item_forge as wire;
    let mut occurrence = [0; 16];
    if ordinal != 0 {
        occurrence.copy_from_slice(c.join_snapshot().game_session_id.as_bytes());
        occurrence[6] = (occurrence[6] & 15) | 0x70;
        occurrence[8] = (occurrence[8] & 63) | 0x80;
        occurrence[15] ^= ordinal;
    }
    let pair = if operation == Operation::Fusion {
        Some(daggers(c)?)
    } else {
        None
    };
    let request = wire::Request {
        operation,
        occurrence,
        first_item: pair.map(|p| p.0),
        second_item: pair.map(|p| p.1),
        boost: false,
        protect: false,
        history_limit: u8::from(ordinal == 0),
    }
    .encode()
    .ok_or("expected canonical forge operation")?;
    let mut seen = Seen::start(c);
    let reply = prep::command_unless_busy(
        c,
        wire::CAPABILITY_ITEM_FORGE_V1,
        wire::COMMAND_TYPE_ITEM_FORGE,
        &request,
    )
    .await?;
    seen.watch(c, Duration::from_millis(600)).await?;
    require(
        reply.status == CommandStatus::Accepted,
        ("expected forge reply", operation, &reply, seen),
    )?;
    Ok(serde_json::from_slice(&reply.payload)?)
}

async fn seek(c: &mut Client, index: u16) -> TestResult {
    use oteryn_protocol_oteryn::browse_field as wire;
    let before = c
        .session_mut()
        .container_views()
        .and_then(|v| v.views.iter().find(|e| e.browse.is_some()))
        .cloned()
        .ok_or("expected browse view, seen none")?;
    let view_id = before.view_id;
    let bytes = wire::encode_browse_field_intent(&wire::BrowseFieldIntent::Seek { view_id, index })
        .map_err(|e| format!("expected seek {index}, encode {e:?}"))?;
    let mut seen = Seen::start(c);
    let reply = prep::command_unless_busy(
        c,
        wire::CAPABILITY_BROWSE_FIELD_V1,
        wire::COMMAND_TYPE_BROWSE_FIELD_INTENT,
        &bytes,
    )
    .await?;
    seen.watch(c, PAUSE).await?;
    let after = c
        .session_mut()
        .container_views()
        .and_then(|v| v.views.iter().find(|v| v.view_id == view_id));
    require(
        after == Some(&before)
            && tree::decode_container_view_result(&reply.payload).ok()
                != Some(tree::ContainerViewOutcome::Opened),
        (
            "expected ignored browse seek",
            index,
            &before,
            after,
            reply,
            seen,
        ),
    )
}

async fn letter(c: &mut Client) -> TestResult<oteryn_protocol_oteryn::item_inscription::Reply> {
    use oteryn_protocol_oteryn::item_inscription as wire;
    let bytes = wire::Request {
        item_handle: held(c, 3505)?.get(),
    }
    .encode()
    .ok_or("expected letter handle")?;
    let mut seen = Seen::start(c);
    let reply = prep::command_unless_busy(
        c,
        wire::CAPABILITY_ITEM_INSCRIPTION_ATTRIBUTION_V1,
        wire::COMMAND_TYPE_ITEM_INSCRIPTION_ATTRIBUTION,
        &bytes,
    )
    .await?;
    seen.watch(c, PAUSE).await?;
    wire::Reply::decode(&reply.payload)
        .ok_or_else(|| format!("expected signed letter reply, seen {reply:?} {seen:?}").into())
}

pub(super) async fn edits(steps: &mut Steps, c: &mut Client) {
    steps
        .check("unchanged-date", 20, async {
            let old = letter(c).await?;
            let h = held(c, 3505)?;
            let mut seen = Seen::start(c);
            seen.watch(c, Duration::from_millis(1100)).await?;
            full_row_e09::write(c, h.get(), old.text.clone()).await?;
            seen.watch(c, PAUSE).await?;
            let new = letter(c).await?;
            require(
                !old.text.is_empty() && old.written_at_unix_ms.is_some() && old == new,
                ("expected unchanged signed letter", old, new, seen),
            )
        })
        .await;
    steps
        .check("erase-signature", 20, async {
            let h = held(c, 3505)?;
            let mut seen = Seen::start(c);
            full_row_e09::write(c, h.get(), String::new()).await?;
            seen.watch(c, PAUSE).await?;
            let r = letter(c).await?;
            require(
                r.text.is_empty() && r.writer_name.is_none() && r.written_at_unix_ms.is_none(),
                ("expected erased text, writer and date", r, seen),
            )
        })
        .await;
}

// map.cpp 529-580. A one-square horizontal throw down from a roof needs
// no intermediate ray tile, but the column above the landing must be empty.
fn edge(world: &BundleWorld, here: TilePos) -> TestResult<(TilePos, TilePos)> {
    let public = |p: TilePos| {
        world.enterable(p)
            && world.facts().house_id(p).is_none()
            && world
                .base()
                .tile(p.x, p.y, p.floor)
                .is_some_and(|t| t.walkable() && !t.no_logout())
    };
    for floor in [-6, -5, -4] {
        for dx in -64..=64 {
            for dy in -64..=64 {
                let from = TilePos {
                    x: here.x.saturating_add_signed(dx),
                    y: here.y.saturating_add_signed(dy),
                    floor,
                };
                if !public(from) {
                    continue;
                }
                for (x, y) in [(0, 1), (1, 0), (0, -1), (-1, 0)] {
                    let to = TilePos {
                        x: from.x.saturating_add_signed(x),
                        y: from.y.saturating_add_signed(y),
                        floor: floor - 1,
                    };
                    if world.base().tile(to.x, to.y, floor).is_none() && public(to) {
                        return Ok((from, to));
                    }
                }
            }
        }
    }
    Err(format!("expected public roof edge near {here:?}, none").into())
}

async fn ledge(steps: &mut Steps, clients: &SeamClients<'_>) {
    prep::declare_seeded(
        ROW,
        "99 and 6 emeralds, bag, amulet, tier 1 and plain daggers, public roof edge",
        "fill a stack past 100 and throw through a clear floor opening",
    );
    let Some((accounts, characters)) = steps
        .check(
            "roof-character",
            30,
            prep::dedicated_slots(clients, &[(1, "NODE_BOOT_P07_ACCOUNT")]),
        )
        .await
    else {
        return;
    };
    let scope = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let Some(mut c) = steps
        .check(
            "roof-stock",
            90,
            prep::connect_world_with_items(scope, 0x7a, &[(BAG, 1), (GEM, 99)]),
        )
        .await
    else {
        return;
    };
    let here = c.world_spatial().actor_position;
    steps
        .check("pack-99", 20, async {
            let bag = held(&c, BAG)?;
            let source = held(&c, GEM)?;
            let mut seen = Seen::start(&mut c);
            let (r, _, _) = prep::move_item_unless_busy(
                &mut c,
                &ItemMoveIntent {
                    source,
                    destination: To::Container(bag, None),
                },
            )
            .await?;
            seen.watch(&mut c, PAUSE).await?;
            require(
                r.outcome == Outcome::Moved && full_e2ef7::units(&c, key(GEM)?) == 0,
                (
                    "expected 99 emeralds moved to bag",
                    r.outcome,
                    c.inventory(),
                    seen,
                ),
            )
        })
        .await;
    steps
        .check(
            "add-six",
            30,
            prep::grant_items(&c, &[(GEM, 6), (3055, 1), (3267, 1)]),
        )
        .await;
    steps
        .check("roof-release", 30, harness_support::seed_logout(&mut c))
        .await;
    steps
        .check(
            "tier-dagger",
            30,
            prep::seed_released_tier(scope, 1, &[3267], 1),
        )
        .await;
    steps
        .check("plain-dagger", 45, async {
            let mut seed = connect_world(scope, 0x77).await?;
            let grant = prep::grant_item(&seed, 3267, 1).await;
            harness_support::seed_logout(&mut seed).await?;
            grant
        })
        .await;
    let target = steps
        .check("find-opening", 45, async {
            let (from, to) = edge(terrain(scope)?, tile(here)?)?;
            prep::place_released_character(scope, 1, ROW, from, "throw down one open floor")
                .await?;
            Ok((from, to))
        })
        .await;
    let Some(mut c) = steps
        .check("roof-login", 45, connect_world(scope, 0x7b))
        .await
    else {
        return;
    };
    steps
        .check("reopen-99", 20, async {
            let h = held(&c, BAG)?;
            let v = full_e2ef3::e2ei_a::open_container(&mut c, h).await?;
            require(
                matches!(v.entries.as_slice(),[e] if e.count.get()==99),
                ("expected one stack of 99", v),
            )
        })
        .await;
    steps
        .check("merge-six", 20, async {
            let source = held(&c, GEM)?;
            let destination = To::Container(held(&c, BAG)?, None);
            let mut seen = Seen::start(&mut c);
            let (r, _, _) = prep::move_item_unless_busy(
                &mut c,
                &ItemMoveIntent {
                    source,
                    destination,
                },
            )
            .await?;
            seen.watch(&mut c, PAUSE).await?;
            require(
                r.outcome == Outcome::Moved && full_e2ef7::units(&c, key(GEM)?) == 0,
                ("expected all six moved", r.outcome, c.inventory(), seen),
            )
        })
        .await;
    for (name, expected) in [("stack-limit", 100), ("stack-excess", 5)] {
        steps
            .check(name, 5, async {
                let entries = nested(&mut c)?;
                let gem = key(GEM)?;
                require(
                    entries.len() == 2
                        && entries
                            .iter()
                            .filter(|e| e.item_definition_ref == gem && e.count.get() == expected)
                            .count()
                            == 1,
                    ("expected one emerald stack of", expected, entries),
                )
            })
            .await;
    }
    steps
        .check("throw-down", 20, async {
            let (from, to) = target.ok_or("expected roof fixture, seen none")?;
            let p = c.world_spatial().actor_position;
            require(tile(p)? == from, ("expected launch tile", from, p))?;
            let source = held(&c, 3055)?;
            let destination = To::Ground(WorldTilePosition {
                x: to.x.into(),
                y: to.y.into(),
                floor: -i16::from(to.floor),
            });
            let mut seen = Seen::start(&mut c);
            let (r, _, _) = prep::move_item_unless_busy(
                &mut c,
                &ItemMoveIntent {
                    source,
                    destination,
                },
            )
            .await?;
            seen.watch(&mut c, Duration::from_millis(500)).await?;
            let amulet = key(3055)?;
            let map = c.session_mut().world_map_snapshot();
            let landing = map
                .as_ref()
                .and_then(|m| m.tiles.iter().find(|t| tile(t.position).ok() == Some(to)));
            require(
                r.outcome == Outcome::Moved
                    && p == c.world_spatial().actor_position
                    && full_e2ef7::units(&c, amulet) == 0
                    && landing.is_some_and(|t| {
                        t.items
                            .iter()
                            .any(|i| i.definition == MapDefinition::Item(amulet) && i.count == 1)
                    }),
                (
                    "expected amulet one floor down",
                    from,
                    to,
                    r.outcome,
                    landing,
                    c.inventory(),
                    seen,
                ),
            )
        })
        .await;
    steps.check("equip-tier", 25, tiered(&mut c)).await;
    steps
        .check("roof-logout", 30, harness_support::seed_logout(&mut c))
        .await;
}

struct Reading {
    from: TilePos,
    placement: Vec<u8>,
    expected: String,
}

fn readings(world: &BundleWorld) -> TestResult<[Option<Reading>; 3]> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let mut found = [None, None, None];
    oteryn_world_bundle::bundle::visit(&bytes, |manifest, sector| {
        if found.iter().all(Option::is_some) {
            return Ok(());
        }
        for t in sector.tiles {
            let at = TilePos {
                x: t.x,
                y: t.y,
                floor: sector.floor,
            };
            for (index, i) in t.items.iter().filter(|i| i.depth == 0).enumerate() {
                if i.attrs.text.is_none() && i.attrs.action.is_none() {
                    continue;
                }
                let Some(id) = manifest
                    .palette
                    .get(i.palette as usize)
                    .and_then(|p| crate::map::palette_appearance(&p.key))
                else {
                    continue;
                };
                let Some(key) = u8::try_from(index)
                    .ok()
                    .and_then(|n| crate::map::view::placement_key(at, n))
                else {
                    continue;
                };
                let mut placement = world.base().digest().to_vec();
                placement.extend_from_slice(&key.to_be_bytes());
                let public = |p: TilePos| {
                    world.enterable(p)
                        && world.facts().house_id(p).is_none()
                        && world
                            .base()
                            .tile(p.x, p.y, p.floor)
                            .is_some_and(|t| t.walkable() && !t.no_logout())
                };
                match id {
                    1646 | 1648 | 1664 | 1666 | 1678 | 1680 | 1687 | 1696 | 5102 | 5111 | 5120
                    | 5129 | 5291 | 5293
                        if found[0].is_none() =>
                    {
                        if let Some(level) = i.attrs.action.and_then(|a| a.checked_sub(1000))
                            && let Some(from) = prep::nearby_start(world, at, |p| {
                                full_row_a17::within(p, at, 1) && public(p)
                            })
                        {
                            found[0] = Some(Reading {
                                from,
                                placement,
                                expected: format!("You see a gate of expertise for level {level}."),
                            });
                        }
                    }
                    2012..=2017 | 2023..=2024 | 5331..=5388 | 17725..=17800 | 17862..=17867
                        if found[1].is_none() =>
                    {
                        let Some(text) = i
                            .attrs
                            .text
                            .as_ref()
                            .filter(|s| !s.is_empty() && s.len() <= 256)
                        else {
                            continue;
                        };
                        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                            let point = |d: i16| TilePos {
                                x: at.x.saturating_add_signed(dx * d),
                                y: at.y.saturating_add_signed(dy * d),
                                floor: at.floor,
                            };
                            if public(point(4)) && public(point(5)) {
                                found[1] = Some(Reading {
                                    from: point(4),
                                    placement: placement.clone(),
                                    expected: format!("You see a sign.\nYou read: {text}"),
                                });
                                found[2] = Some(Reading {
                                    from: point(5),
                                    placement: placement.clone(),
                                    expected: "You see a sign.\nYou are too far away to read it"
                                        .into(),
                                });
                                break;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    })?;
    Ok(found)
}

async fn reading(steps: &mut Steps, clients: &SeamClients<'_>) {
    prep::declare_seeded(
        ROW,
        "gate and sign viewpoints, blank and stamped letters, two fish and grapes",
        "exercise both sides of the four-square reading boundary and food hotkeys",
    );
    let Some((accounts, characters)) = steps
        .check(
            "reader",
            30,
            prep::dedicated_slots(clients, &[(1, "NODE_BOOT_C06_CASTER_ACCOUNT")]),
        )
        .await
    else {
        return;
    };
    let scope = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    if let Some(mut c) = steps
        .check(
            "food",
            75,
            prep::connect_world_with_items(
                scope,
                0x71,
                &[(3505, 1), (3506, 1), (3578, 2), (3592, 2)],
            ),
        )
        .await
    {
        steps
            .check("hidden-count", 20, look(&mut c, 3592, "You see grapes."))
            .await;
        steps
            .check("fish-plural", 20, look(&mut c, 3578, "You see 2 fish."))
            .await;
        for (step, id, count, message, speech) in [
            ("several-fish", 3578, 2, "Using one of 2 fish...", "Munch."),
            ("last-fish", 3578, 1, "Using the last fish...", "Munch."),
            ("grapes", 3592, 2, "Using one of grapes...", "Yum."),
        ] {
            steps
                .check(step, 20, async {
                    let k = key(id)?;
                    let payload = use_wire::encode_item_use_intent(&use_wire::UseIntent {
                        target: use_wire::UseTarget::ItemByDefinition(k),
                        use_with: None,
                        use_with_map_item: None,
                        use_with_position: None,
                    })
                    .map_err(|e| format!("food {id} encode {e:?}"))?;
                    let before = full_e2ef7::units(&c, k);
                    let mut seen = Seen::start(&mut c);
                    let reply = prep::use_payload_unless_busy(&mut c, &payload).await?;
                    seen.watch(&mut c, Duration::from_millis(500)).await?;
                    let cues = [Cue::Text(message.into()), Cue::Text(speech.into())];
                    let after = full_e2ef7::units(&c, k);
                    require(
                        before == count
                            && after + 1 == count
                            && reply.status == CommandStatus::Accepted
                            && seen.missing(&cues).is_empty(),
                        (
                            id,
                            "expected one consumed from",
                            count,
                            cues,
                            before,
                            after,
                            reply,
                            seen,
                        ),
                    )
                })
                .await;
        }
        steps
            .check("stamped-letter", 20, async {
                use oteryn_protocol_oteryn::item_inscription as wire;
                let bytes = wire::Request {
                    item_handle: held(&c, 3506)?.get(),
                }
                .encode()
                .ok_or("expected stamped letter handle")?;
                let mut seen = Seen::start(&mut c);
                let r = prep::command_unless_busy(
                    &mut c,
                    wire::CAPABILITY_ITEM_INSCRIPTION_READ_V1,
                    wire::COMMAND_TYPE_ITEM_INSCRIPTION_READ,
                    &bytes,
                )
                .await?;
                seen.watch(&mut c, PAUSE).await?;
                let data = wire::Reply::decode(&r.payload);
                require(
                    r.status == CommandStatus::Accepted
                        && data
                            .as_ref()
                            .is_some_and(|v| !v.writable && v.text.is_empty()),
                    ("expected read-only blank stamped letter", r, data, seen),
                )
            })
            .await;
        let origin = tile(c.world_spatial().actor_position);
        if let Some(h) = steps
            .check("drop-letter", 20, drop_item(&mut c, 3505, 0, 0))
            .await
        {
            steps
                .check("write-nearby", 20, async {
                    let mut seen = Seen::start(&mut c);
                    full_row_e09::write(&mut c, h.get(), "A27".into()).await?;
                    seen.watch(&mut c, PAUSE).await
                })
                .await;
            steps
                .check("write-too-far", 50, async {
                    use oteryn_protocol_oteryn::mail;
                    let at = origin?;
                    let world = terrain(scope)?;
                    let path = route(world, at, |p| {
                        p.floor == at.floor && p.x.abs_diff(at.x).max(p.y.abs_diff(at.y)) == 2
                    })
                    .ok_or("expected two-tile letter viewpoint, none")?;
                    walk(&mut c, world, &path).await?;
                    let bytes = mail::encode_intent(&mail::MailIntent::WriteText {
                        item_handle: h.get(),
                        text: "remote edit".into(),
                    })
                    .map_err(|e| format!("letter write encode {e:?}"))?;
                    let mut seen = Seen::start(&mut c);
                    let r = prep::command_unless_busy(
                        &mut c,
                        mail::CAPABILITY_MAIL_V1.into(),
                        mail::COMMAND_TYPE_MAIL.into(),
                        &bytes,
                    )
                    .await?;
                    seen.watch(&mut c, PAUSE).await?;
                    let now = tile(c.world_spatial().actor_position)?;
                    require(
                        !full_row_a17::within(now, at, 1)
                            && r.payload != [mail::MailOutcome::TextWritten as u8]
                            && seen
                                .missing(&[Cue::Text("Sorry, not possible.".into())])
                                .is_empty(),
                        (
                            "expected write refusal at distance two: Sorry, not possible.",
                            at,
                            now,
                            r,
                            seen,
                        ),
                    )
                })
                .await;
        }
        steps
            .check("food-release", 30, harness_support::seed_logout(&mut c))
            .await;
    }
    let Some(places) = steps
        .check("authored-text", 45, async { readings(terrain(scope)?) })
        .await
    else {
        return;
    };
    for (step, place) in ["level-door", "sign-four", "sign-five"]
        .into_iter()
        .zip(places)
    {
        steps
            .check(step, 60, async {
                let place =
                    place.ok_or_else(|| format!("expected {step} fixture, none in bundle"))?;
                prep::place_released_character(
                    scope,
                    1,
                    ROW,
                    place.from,
                    "read from a measured tile",
                )
                .await?;
                let mut c = connect_world(scope, 0x72).await?;
                let check = async {
                    let revision = prep::published_revision(&mut c, &place.placement)?;
                    let target = ItemLookTarget::WorldObject(use_wire::WorldObjectTarget {
                        placement: place.placement,
                        expected_revision: revision,
                    });
                    let mut seen = Seen::start(&mut c);
                    let text = look_sweep::text(&mut c, target).await?;
                    seen.answered(text.clone());
                    seen.watch(&mut c, PAUSE).await?;
                    require(
                        tile(c.world_spatial().actor_position)? == place.from
                            && text == place.expected,
                        ("expected reading", place.from, place.expected, text, seen),
                    )
                }
                .await;
                let logout = harness_support::seed_logout(&mut c).await;
                check.and(logout)
            })
            .await;
    }
}

// player.cpp 2565-2623. Neither pile alone pays for Basic Strike. Likewise
// neither the five platinum nor the bank deposit alone covers the fee.
async fn stashed(steps: &mut Steps, clients: &SeamClients<'_>) {
    use oteryn_protocol_oteryn::stash as wire;
    prep::declare_seeded(
        ROW,
        "20 protective charms, 5 platinum coins, 7000 bank gold, sword, tome access and shrine position",
        "verify the split recipe and payment without an alternative source",
    );
    let Some((accounts, characters)) = steps
        .check(
            "stash-character",
            30,
            prep::dedicated_slots(clients, &[(1, "NODE_BOOT_C19B_KNIGHT_ACCOUNT")]),
        )
        .await
    else {
        return;
    };
    let scope = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let Some(mut c) = steps
        .check(
            "stash-items",
            90,
            prep::connect_world_with_items(scope, 0x79, &[(3035, 5), (SWORD, 1), (MATERIAL, 20)]),
        )
        .await
    else {
        return;
    };
    steps
        .check("stash-half", 65, async {
            let world = terrain(scope)?;
            let start = tile(c.world_spatial().actor_position)?;
            let path = route(world, start, |p| near_locker(world, p))
                .ok_or("expected reachable locker, seen none")?;
            let mut seen = Seen::start(&mut c);
            walk(&mut c, world, &path).await?;
            seen.watch(&mut c, PAUSE).await?;
            let action = wire::StashAction::StowQuantity {
                handle: held(&c, MATERIAL)?,
                amount: 10,
            };
            let bytes = wire::encode_stash_intent(wire::StashIntent { page: 0, action })
                .map_err(|e| format!("expected stow 10, encode {e:?}"))?;
            let r = prep::command_unless_busy(
                &mut c,
                wire::CAPABILITY_STASH_V1,
                wire::COMMAND_TYPE_STASH_INTENT,
                &bytes,
            )
            .await?;
            seen.watch(&mut c, PAUSE).await?;
            let reply = c.session_mut().decode_stash_reply(&r.payload)?;
            require(
                r.status == CommandStatus::Accepted
                    && reply.outcome == wire::StashOutcome::Committed
                    && reply.stowed_quantity == 10
                    && full_e2ef7::units(&c, key(MATERIAL)?) == 10,
                (
                    "expected ten carried and ten stashed",
                    reply,
                    c.inventory(),
                    seen,
                ),
            )
        })
        .await;
    let from = c.world_spatial().actor_position;
    steps
        .check("stash-release", 30, harness_support::seed_logout(&mut c))
        .await;
    let Some(mut c) = steps
        .check("stash-shrine", 90, async {
            prep::seed_quest_track(
                scope,
                1,
                "oteryn:quest.forgotten_knowledge_quest",
                "oteryn:quest-progress/quest/u11_02/forgotten_knowledge/tomes",
                1,
            )
            .await?;
            full_row_e06::deposit_bank_gold(scope, 1, ROW, 7000).await?;
            let (_, at) = client_row_m05::nearest_public_door(
                terrain(scope)?,
                tile(from)?,
                full_e2ef7::shrine_positions()?.into_iter(),
                |p| *p,
            )
            .ok_or("expected accessible shrine, none")?;
            prep::place_released_character(scope, 1, ROW, at, "use carried and stashed charms")
                .await?;
            connect_world(scope, 0x7c).await
        })
        .await
    else {
        return;
    };
    let before = steps
        .check("mixed-payment", 20, async {
            let gold = full_e2ef7::player_gold(&mut c).await?;
            let bank = full_row_a10::bank_gold(&mut c).await?;
            require(
                gold >= 7500 && bank < 7500 && gold.saturating_sub(bank) < 7500,
                ("expected combined funds only to cover 7500", gold, bank),
            )?;
            Ok((gold, bank))
        })
        .await;
    let mut seen = Seen::start(&mut c);
    steps
        .check("apply-stashed", 25, async {
            let carried = full_e2ef7::units(&c, key(MATERIAL)?);
            let active = full_e2ef7::apply_imbue(&mut c, key(SWORD)?, 1, 1).await?;
            seen.watch(&mut c, PAUSE).await?;
            require(
                carried == 10
                    && full_e2ef7::units(&c, key(MATERIAL)?) == 0
                    && active.remaining_ms == 72_000_000,
                (
                    "expected 10 carried + 10 stashed for 20 hours",
                    carried,
                    active,
                    c.inventory(),
                    &seen,
                ),
            )
        })
        .await;
    steps
        .check(
            "stash-notice",
            5,
            seen.require(
                &mut c,
                Duration::from_secs(1),
                &[Cue::Text(
                    "Using 10x protective charm from your stash. ".into(),
                )],
            ),
        )
        .await;
    steps
        .check("bank-and-pack", 20, async {
            let (gold, bank) = before.ok_or("expected split funds before applying, missing")?;
            let after = full_e2ef7::player_gold(&mut c).await?;
            let remaining = full_row_a10::bank_gold(&mut c).await?;
            require(
                after + 7500 == gold
                    && remaining < bank
                    && after.saturating_sub(remaining) < gold.saturating_sub(bank),
                (
                    "expected 7500 from both balances",
                    gold,
                    bank,
                    after,
                    remaining,
                ),
            )
        })
        .await;
    steps
        .check("stash-logout", 30, harness_support::seed_logout(&mut c))
        .await;
}

// game.cpp searchForItem matches both definition and the requested tier.
async fn tiered(c: &mut Client) -> TestResult {
    use oteryn_protocol_oteryn::hotkey_equip as wire;
    let definition = key(3267)?;
    let pair = daggers(c)?;
    let payload = wire::TieredRequest {
        request: wire::Request { definition },
        upgrade_tier: Some(1),
    }
    .encode()
    .ok_or("expected tier 1 request")?;
    let mut seen = Seen::start(c);
    let r = prep::command_unless_busy(
        c,
        wire::CAPABILITY_HOTKEY_EQUIP_V1,
        wire::COMMAND_TYPE_HOTKEY_EQUIP,
        &payload,
    )
    .await?;
    seen.watch(c, PAUSE).await?;
    let equipped = c
        .inventory()
        .and_then(|v| {
            v.equipment
                .iter()
                .find(|e| e.item.item_definition_ref == definition)
        })
        .map(|e| e.item.handle);
    require(
        r.status == CommandStatus::Accepted
            && wire::decode_reply(&r.payload).ok() == Some(Outcome::Moved)
            && equipped.is_some(),
        ("expected tier-one dagger worn", pair, equipped, r, &seen),
    )?;
    let worn = equipped.ok_or("expected worn dagger, seen none")?;
    for (handle, tier) in [(worn, 1), (held(c, 3267)?, 0)] {
        let bytes = inspect_wire::encode_request(inspect_wire::Request::Item(handle))
            .map_err(|e| format!("inspect dagger {handle}, seen {e:?}"))?;
        let reply = prep::command_unless_busy(
            c,
            inspect_wire::CAPABILITY_INSPECTION_V1,
            inspect_wire::COMMAND_TYPE_INSPECTION,
            &bytes,
        )
        .await?;
        seen.watch(c, PAUSE).await?;
        let item = inspect_wire::decode_reply(&reply.payload);
        require(reply.status==CommandStatus::Accepted && item.as_ref().is_ok_and(|r|matches!(r.items.as_slice(),[d] if d.tier==tier && d.definition_ref==definition.get())),("expected dagger tier",handle,tier,item,&seen))?;
    }
    Ok(())
}

pub(super) async fn blocked_trade(
    c: &mut Client,
    scope: &SeamClients<'_>,
    to: TilePos,
) -> TestResult {
    prep::declare_seeded(
        ROW,
        "trade partner across the wall",
        "same floor, exactly two tiles apart with a blocked ray",
    );
    let mut peer = full_e2ef4::keep_alive(c, async {
        prep::place_released_character(scope, 0, ROW, to, "stand across the wall").await?;
        connect_character(scope, 0xa8, 0).await
    })
    .await?;
    let check = async {
        let actual = tile(peer.world_spatial().actor_position)?;
        require(actual == to, ("expected partner across wall", to, actual))?;
        let actor = full_row_a07::own_actor(&peer)?;
        full_e2ef4::keep_alive(
            &mut peer,
            refuse_trade(c, actor, "Creature is not reachable."),
        )
        .await
    }
    .await;
    let logout = full_e2ef4::keep_alive(c, harness_support::seed_logout(&mut peer)).await;
    check.and(logout)
}

// game.cpp:5328 counts the offered root. One bag, five backpacks and
// 19 + 19 + 19 + 19 + 18 separate crystal rings make exactly 100 objects.
async fn large_offer(steps: &mut Steps, clients: &SeamClients<'_>) {
    prep::declare_seeded(
        ROW,
        "bag, five backpacks, 95 crystal rings",
        "check both sides of the 100-object trade boundary",
    );
    let Some((accounts, characters)) = steps
        .check(
            "large-offer-players",
            30,
            prep::dedicated_slots(
                clients,
                &[
                    (1, "NODE_BOOT_C03_KNIGHT_ACCOUNT"),
                    (0, "NODE_BOOT_C06_PEER_ACCOUNT"),
                ],
            ),
        )
        .await
    else {
        return;
    };
    let scope = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let Some(mut c) = steps.check("load-offer", 360, pack_offer(scope)).await else {
        return;
    };
    steps
        .check(
            "nested-weight",
            20,
            look(&mut c, BAG, "It weighs 182.60 oz."),
        )
        .await;
    if let Some(mut peer) = steps
        .check(
            "large-offer-partner",
            45,
            full_e2ef4::keep_alive(&mut c, connect_character(scope, 0xf1, 0)),
        )
        .await
    {
        steps
            .check("stand-by-offer", 45, async {
                let here = tile(c.world_spatial().actor_position)?;
                full_e2ef4::keep_alive(
                    &mut c,
                    full_row_a17::walk_beside(&mut peer, terrain(scope)?, here),
                )
                .await
            })
            .await;
        let offered = steps
            .check("trade-100", 22, async {
                let partner = full_row_a07::own_actor(&peer)?;
                let item = held(&c, BAG)?.get();
                full_e2ef4::keep_alive(
                    &mut peer,
                    trade_command(
                        &mut c,
                        trade::Intent::Offer { partner, item },
                        trade::ResultCode::Offered,
                    ),
                )
                .await
            })
            .await;
        if offered.is_some() {
            for (step, child, text) in [
                (
                    "child-already-offered",
                    true,
                    "This item is already being traded.",
                ),
                (
                    "seller-busy",
                    false,
                    "You are already trading. Finish this trade first.",
                ),
            ] {
                steps
                    .check(step, 20, async {
                        let partner = full_row_a07::own_actor(&peer)?;
                        let h = if child {
                            nested(&mut c)?
                                .first()
                                .ok_or("expected child backpack, seen none")?
                                .handle
                        } else {
                            held(&c, 3007)?
                        };
                        full_e2ef4::keep_alive(
                            &mut peer,
                            refuse_item(&mut c, partner, h.get(), text),
                        )
                        .await
                    })
                    .await;
            }
        }
        steps
            .check(
                "add-object-101",
                20,
                full_e2ef4::keep_alive(&mut peer, put_into(&mut c, 3007, BAG, 6)),
            )
            .await;
        steps
            .check("changed-offer-cancelled", 10, async {
                let mut seen = Seen::start(&mut peer);
                seen.watch(&mut peer, PAUSE).await?;
                let seller = c.session_mut().player_trade_state();
                let buyer = peer.session_mut().player_trade_state();
                require(
                    offered.is_some()
                        && [&seller, &buyer].into_iter().all(|side| {
                            side.as_ref().is_some_and(|s| {
                                s.phase == 4 && s.reason == 2 && s.message == "Trade cancelled."
                            })
                        }),
                    (
                        "expected both trades cancelled after adding a ring",
                        seller,
                        buyer,
                        seen,
                    ),
                )
            })
            .await;
        if c.session_mut()
            .player_trade_state()
            .is_some_and(|s| s.phase == 1)
        {
            steps
                .check(
                    "release-offer",
                    20,
                    full_e2ef4::keep_alive(
                        &mut peer,
                        trade_command(&mut c, trade::Intent::Cancel, trade::ResultCode::Cancelled),
                    ),
                )
                .await;
        }
        steps
            .check("trade-101", 22, async {
                let partner = full_row_a07::own_actor(&peer)?;
                full_e2ef4::keep_alive(
                    &mut peer,
                    refuse_trade(&mut c, partner, "You can not trade more than 100 items."),
                )
                .await
            })
            .await;
        steps
            .check(
                "buyer-logout",
                30,
                full_e2ef4::keep_alive(&mut c, harness_support::seed_logout(&mut peer)),
            )
            .await;
    }
    steps
        .check("seller-logout", 30, harness_support::seed_logout(&mut c))
        .await;
}

async fn pack_offer(scope: &SeamClients<'_>) -> TestResult<Client> {
    let mut c = connect_world(scope, 0xf0).await?;
    let result: TestResult = async {
        for pack in 0..5 {
            for half in 0..2 {
                let mut items = Vec::new();
                if pack == 0 && half == 0 {
                    items.push((BAG, 1));
                }
                if half == 0 {
                    items.push((2854, 1));
                }
                items.push((3007, if half == 0 { 10 } else { 9 }));
                let inventory = c.inventory().ok_or("expected starter inventory")?;
                let slots = items.iter().map(|(_, n)| *n as usize).sum::<usize>();
                require(
                    inventory.entries.len() + slots <= 20,
                    ("expected room in 20 slots", pack, half, inventory, &items),
                )?;
                prep::grant_items(&c, &items).await?;
                harness_support::seed_logout(&mut c).await?;
                wait_character_released(scope, 1).await?;
                c = connect_world(scope, 0xf0).await?;
                let bp = held(&c, 2854)?;
                let view = full_e2ef3::e2ei_a::open_container(&mut c, bp).await?;
                let start = half * 10;
                require(
                    view.entries.len() == start,
                    ("expected ring count after admission", start, view),
                )?;
                let end = if half == 0 {
                    10
                } else if pack == 4 {
                    18
                } else {
                    19
                };
                for count in start + 1..=end {
                    put_into(&mut c, 3007, 2854, count).await?;
                }
            }
            let bag = held(&c, BAG)?;
            let view = full_e2ef3::e2ei_a::open_container(&mut c, bag).await?;
            require(
                view.entries.len() == pack,
                ("expected filled backpacks", pack, view),
            )?;
            put_into(&mut c, 2854, BAG, pack + 1).await?;
        }
        Ok(())
    }
    .await;
    if let Err(error) = result {
        harness_support::seed_logout(&mut c).await?;
        return Err(error);
    }
    Ok(c)
}

async fn put_into(c: &mut Client, id: u32, parent: u32, count: usize) -> TestResult {
    let source = held(c, id)?;
    let h = held(c, parent)?;
    let mut seen = Seen::start(c);
    let (reply, _, _) = prep::move_item_unless_busy(
        c,
        &ItemMoveIntent {
            source,
            destination: To::Container(h, None),
        },
    )
    .await?;
    seen.watch(c, PAUSE).await?;
    let k = key(id)?;
    let view = c
        .session_mut()
        .container_views()
        .and_then(|v| v.views.iter().find(|x| x.container_handle == h));
    require(
        reply.outcome == Outcome::Moved
            && view.is_some_and(|v| {
                v.entries.len() == count && v.entries.iter().any(|e| e.item_definition_ref == k)
            }),
        (
            "expected item, container and new count",
            id,
            parent,
            count,
            reply.outcome,
            view,
            seen,
        ),
    )
}

pub(super) async fn take_gems(c: &mut Client) -> TestResult {
    let k = key(GEM)?;
    let source = nested(c)?
        .into_iter()
        .find(|e| e.item_definition_ref == k && e.count.get() == 7)
        .ok_or("expected seven nested emeralds, seen none")?
        .handle;
    let mut seen = Seen::start(c);
    let (r, _, _) = prep::move_item_unless_busy(
        c,
        &ItemMoveIntent {
            source,
            destination: To::MainBackpack,
        },
    )
    .await?;
    seen.watch(c, PAUSE).await?;
    let left = nested(c)?;
    require(
        r.outcome == Outcome::Moved && left.is_empty() && full_e2ef7::units(c, k) == 7,
        (
            "expected all seven emeralds in parent",
            r.outcome,
            left,
            c.inventory(),
            seen,
        ),
    )
}

pub(super) async fn distant(
    steps: &mut Steps,
    scope: &SeamClients<'_>,
    c: &mut Client,
    peer: &mut Client,
    ground: Option<ItemHandle>,
) {
    let Some((world, at)) = steps
        .check("ground-source", 10, async {
            let world = terrain(scope)?;
            let p = c.world_spatial().actor_position;
            let h = ground.ok_or("expected dropped vial, none")?;
            let map = c
                .session_mut()
                .world_map_snapshot()
                .ok_or("expected map for dropped vial")?;
            let origin = map
                .tiles
                .iter()
                .find(|t| {
                    t.items
                        .iter()
                        .any(|i| matches!(i.origin,MapOrigin::Handle(x) if x==h))
                })
                .ok_or_else(|| format!("expected vial {h} on map near {p:?}, seen none"))?;
            Ok((world, tile(origin.position)?))
        })
        .await
    else {
        return;
    };
    for trade_first in [true, false] {
        let step = if trade_first {
            "distant-offer-position"
        } else {
            "distant-browse-position"
        };
        steps
            .check(step, 30, async {
                let partner = tile(peer.world_spatial().actor_position)?;
                let path = route(world, tile(c.world_spatial().actor_position)?, |p| {
                    p.floor == at.floor
                        && p.x.abs_diff(at.x).max(p.y.abs_diff(at.y)) == 2
                        && full_row_a17::within(p, partner, 2)
                        && p != partner
                })
                .ok_or("expected reachable two-square vial viewpoint, none")?;
                full_e2ef4::keep_alive(peer, walk(c, world, &path)).await?;
                let actual = tile(c.world_spatial().actor_position)?;
                require(
                    actual.floor == at.floor
                        && actual.x.abs_diff(at.x).max(actual.y.abs_diff(at.y)) == 2,
                    ("expected distance two", at, actual),
                )
            })
            .await;
        if trade_first {
            steps
                .check(
                    "distant-weight",
                    20,
                    full_e2ef4::keep_alive(peer, async {
                        let h = ground.ok_or("expected vial handle, none")?;
                        let mut seen = Seen::start(c);
                        let text = look_sweep::text(c, ItemLookTarget::Item(h)).await?;
                        seen.answered(&text);
                        seen.watch(c, PAUSE).await?;
                        require(
                            text == "You see a vial. It is empty.",
                            ("expected empty vial without weight", text, seen),
                        )
                    }),
                )
                .await;
            let offered = steps
                .check("distant-offer", 25, async {
                    let partner = full_row_a07::own_actor(peer)?;
                    let item = ground.ok_or("expected vial handle, none")?.get();
                    let elapsed = full_e2ef4::keep_alive(
                        peer,
                        timed_trade(
                            c,
                            trade::Intent::Offer { partner, item },
                            trade::ResultCode::Offered,
                        ),
                    )
                    .await?;
                    let now = tile(c.world_spatial().actor_position)?;
                    require(
                        full_row_a17::within(now, at, 1) && elapsed >= Duration::from_millis(400),
                        ("expected retry after 400ms next to vial", at, now, elapsed),
                    )
                })
                .await;
            if offered.is_some() {
                steps
                    .check(
                        "cancel-distant",
                        20,
                        full_e2ef4::keep_alive(
                            peer,
                            trade_command(c, trade::Intent::Cancel, trade::ResultCode::Cancelled),
                        ),
                    )
                    .await;
            }
        } else {
            steps
                .check(
                    "distant-browse",
                    25,
                    full_e2ef4::keep_alive(peer, async {
                        let start = tokio::time::Instant::now();
                        let mut seen = Seen::start(c);
                        let entries = look_sweep::browse(
                            c,
                            WorldTilePosition {
                                x: at.x.into(),
                                y: at.y.into(),
                                floor: -i16::from(at.floor),
                            },
                        )
                        .await?;
                        let elapsed = start.elapsed();
                        seen.watch(c, PAUSE).await?;
                        let now = tile(c.world_spatial().actor_position)?;
                        let vial = key(2874)?;
                        require(
                            elapsed >= Duration::from_millis(400)
                                && full_row_a17::within(now, at, 1)
                                && entries.iter().any(|e| e.item_definition_ref == vial),
                            (
                                "expected browse after 400ms next to vial",
                                at,
                                now,
                                elapsed,
                                entries,
                                seen,
                            ),
                        )
                    }),
                )
                .await;
        }
    }
}
