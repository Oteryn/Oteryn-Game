//! Selected six-leg Trader journey through production NPC_TALK, fee, MINT and Quest owners.

use super::fixture::{Harness, debug, id};

use super::{TestResult, quest_world_callbacks_fixtures as quest_world_callbacks};

use crate::foundation::{
    MovementFacing, MovementLocalPosition, NpcPlacement, NpcPlacementTable, NpcPlacements,
};

use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{AdmittedSession, FreshAdmissionAuthority, UseCommand},
};

use crate::map::overlay::TilePos;

use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};

use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};

use oteryn_protocol_oteryn::world_object::UseDisposition;

use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

#[path = "questpc8_trader/world.rs"]
mod fixture_world;
#[path = "questpc8_trader/vase.rs"]
mod vase;

const STAGE: &str = "oteryn:quest-progress/chosen/travelling-trader/stage";

const QUEST: &str = "oteryn:quest.the_travelling_trader_quest";

async fn sell_intent(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    npc: EntityRef,
) -> TestResult<oteryn_protocol_oteryn::npc_service::NpcTradeIntent> {
    use oteryn_protocol_oteryn::npc_service::NpcTradeSide;
    let intent = trade_intent(
        owner,
        npc,
        "oteryn:npc.rashid",
        "oteryn:item.tibia.i3364",
        NpcTradeSide::Sell,
    )
    .await?;
    assert_eq!(intent.expected_unit_price, 30000);
    Ok(intent)
}

pub(super) async fn trade_intent(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    npc: EntityRef,
    npc_key: &str,
    item: &str,
    side: oteryn_protocol_oteryn::npc_service::NpcTradeSide,
) -> TestResult<oteryn_protocol_oteryn::npc_service::NpcTradeIntent> {
    use oteryn_protocol_oteryn::npc_service::NpcTradeIntent;
    let book = owner.states.chat.npc_talk().ok_or("NPC book")?;
    let entry = book.get(npc_key).ok_or("NPC trade service")?;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let eligible: Vec<_> = entry
        .offers()
        .iter()
        .filter(|offer| {
            crate::gameplay_transport::item_ref_admission::generation_item_facts(
                native,
                &crate::durability::item_mint::TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: offer.item.key.clone(),
                    revision_ref: offer.item.revision.clone(),
                },
            )
            .is_ok_and(|facts| {
                facts.weight.is_some()
                    && !matches!(
                        facts.stack,
                        crate::durability::item_transfer::ItemStackClass::Unknown
                    )
            })
        })
        .cloned()
        .collect();
    let runtime = owner.runtime.lock().await;
    let index = crate::gameplay_transport::item_ref_admission::pinned_index(
        &runtime,
        owner.active_generation,
    )
    .ok_or("item index")?;
    let (offer_index, (shown, _)) = oteryn_gameplay_npc::npc_command::projected(&eligible, index)
        .enumerate()
        .find(|(_, (shown, source))| source.item.key == item && shown.side == side)
        .ok_or("source trade offer")?;
    Ok(NpcTradeIntent {
        npc_actor: npc,
        catalogue_revision: book.catalogue_revision(),
        offer_index: u32::try_from(offer_index)?,
        side: shown.side,
        quantity: 1,
        expected_unit_price: shown.unit_price,
    })
}

pub(super) async fn sell(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    intent: oteryn_protocol_oteryn::npc_service::NpcTradeIntent,
    number: u64,
    expected: bool,
) -> TestResult {
    use crate::gameplay_transport::npc_trade_command::NpcTradeStep;
    let result = owner
        .npc_trade(
            admitted.runtime_actor.ok_or("actor")?,
            command(owner, admitted, number).await?,
            intent,
        )
        .await;
    match result {
        NpcTradeStep::Traded => assert!(expected, "locked quest must refuse sale"),
        NpcTradeStep::Refused(refusal) => {
            assert!(!expected, "completed journey must admit source sale");
            assert_eq!(refusal.disposition, NpcIntentDisposition::Rejected);
        }
        NpcTradeStep::Unknown | NpcTradeStep::Retryable => return Err("SELL outcome must be retained".into()),
    }
    Ok(())
}

const NPCS: [(&str, u16, u16, i8); 5] = [
    ("willard", 33214, 31793, -6),
    ("snake_eye", 32657, 32189, -8),
    ("miraia", 33238, 32482, -7),
    ("briasol", 32636, 31667, -8),
    ("uzgod", 32664, 31894, -9),
];

pub(super) fn world() -> TestResult<crate::map::boot::BundleWorld> {
    fixture_world::world()
}

fn production_placements(rashid: NpcPlacement) -> TestResult<Vec<NpcPlacements>> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let index: serde_json::Value = serde_json::from_slice(&std::fs::read(
        root.join("content/world/npc-placements/index.json"),
    )?)?;
    let mut found = std::collections::BTreeMap::new();
    for shard in index["shards"].as_array().ok_or("NPC shards")? {
        let document: serde_json::Value = serde_json::from_slice(&std::fs::read(
            root.join(shard.as_str().ok_or("NPC shard")?),
        )?)?;
        for record in document["records"].as_array().ok_or("NPC records")? {
            let declaration = &record["declaration"];
            let key = declaration["npc"].as_str().ok_or("NPC key")?;
            let selected = if key == "oteryn:npc.rashid" {
                Some((rashid.x, rashid.y, rashid.floor))
            } else {
                NPCS.iter()
                    .find(|(name, _, _, _)| key == format!("oteryn:npc.{name}"))
                    .map(|(_, x, y, f)| (*x, *y, *f))
            };
            let Some(expected) = selected else {
                continue;
            };
            let c = &declaration["cell"];
            let actual = (
                u16::try_from(c["x"].as_u64().ok_or("NPC x")?)?,
                u16::try_from(c["y"].as_u64().ok_or("NPC y")?)?,
                -i8::try_from(c["floor"].as_u64().ok_or("NPC floor")?)?,
            );
            if actual != expected {
                continue;
            }
            let p = NpcPlacement {
                x: actual.0,
                y: actual.1,
                floor: actual.2,
                direction: if key == "oteryn:npc.rashid" {
                    MovementFacing::South
                } else {
                    MovementFacing::North
                },
            };
            assert!(
                found
                    .insert(
                        key.to_owned(),
                        NpcPlacements {
                            key: key.into(),
                            placements: vec![p]
                        }
                    )
                    .is_none(),
                "one exact source placement per selected NPC"
            );
        }
    }
    assert_eq!(
        found.len(),
        6,
        "all six source NPCs must be present in production placement authoring"
    );
    Ok(found.into_values().collect())
}

async fn stage(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT COALESCE((SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2),-1)")
        .bind(id(41).as_slice()).bind(STAGE).fetch_one(&h.pool).await?)
}

pub(super) async fn quantity(h: &Harness, item: u32) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT COALESCE(sum(i.quantity),0)::bigint FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c JOIN game_item_instances i ON i.item_instance_id=c.item WHERE i.definition_production_key=$3 AND i.lifecycle=1")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(format!("oteryn:item.tibia.i{item}")).fetch_one(&h.pool).await?)
}

pub(super) async fn gold(h: &Harness) -> TestResult<i64> {
    Ok(quantity(h, 3031).await?
        + 100 * quantity(h, 3035).await?
        + 10_000 * quantity(h, 3043).await?)
}

async fn fee_count(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_quest_reward_fees")
            .fetch_one(&h.pool)
            .await?,
    )
}

pub(super) async fn command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    number: u64,
) -> TestResult<UseCommand> {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    Ok(UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: number,
        item_fence: Some(fence.item_fence()),
    })
}

async fn talk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    next: &mut u64,
    texts: &[&str],
    expected: NpcIntentDisposition,
) -> TestResult {
    // A resumed connection must have real ingress history, and snapshot admission
    // clears NPC engagement. Keep each greeting, topic and confirmation together.
    owner.refresh_quest_session(admitted.game_session_id, false).await;
    assert_eq!(*next, admitted.continuity.next_command_id);
    let greeting = (texts.first() != Some(&"hi")).then_some("hi");
    let commands: Vec<_> = greeting.into_iter().chain(texts.iter().copied())
        .enumerate().map(|(offset, text)| Ok((*next + u64::try_from(offset)?, text)))
        .collect::<TestResult<_>>()?;
    match expected {
        NpcIntentDisposition::Ok => super::grizzly_npc_fixtures::wire::talk(owner, admitted, npc, &commands).await?,
        NpcIntentDisposition::Rejected => super::grizzly_npc_fixtures::wire::talk_refused(owner, admitted, npc, &commands).await?,
        _ => return Err("unexpected conversation expectation".into()),
    }
    *next = admitted.continuity.next_command_id;
    Ok(())
}

pub(super) async fn say(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    next: &mut u64,
    texts: &[&str],
) -> TestResult {
    talk(owner, admitted, npc, next, texts, NpcIntentDisposition::Ok).await
}

pub(super) async fn teleport(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    destination: MovementLocalPosition,
) -> TestResult {
    let _permit = owner.optional_spell_lane_permit().await.ok_or("lane")?;
    let map = owner.bundle_map().ok_or("map")?;
    let mut runtime = owner.runtime.lock().await;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let before = runtime.read_actor_position(actor).map_err(debug)?;
    let doors = crate::map::floor::BundleDoors(map.facts.doors());
    let proof = crate::map::floor::prepare_quest_callback_teleport(
        &runtime,
        &owner.movement_cells,
        actor,
        admitted.game_session_id,
        before,
        destination,
        false,
        &doors,
    )
    .map_err(debug)?;
    runtime.commit_source_step(proof).map_err(debug)?;
    Ok(())
}

pub(super) async fn visit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    key: &str,
) -> TestResult<EntityRef> {
    let (entity, at) = {
        let runtime = owner.runtime.lock().await;
        let npc = runtime
            .visible_entities()
            .npcs
            .into_iter()
            .find(|n| runtime.npc_key(n.actor) == Some(key))
            .ok_or("source NPC")?;
        (
            EntityRef {
                identity: npc.actor.placement_identity(),
                generation: npc.generation,
            },
            runtime
                .read_scene_actor_position(npc.actor)
                .map_err(debug)?
                .position(),
        )
    };
    teleport(owner, admitted, MovementLocalPosition { x: at.x - 1, ..at }).await?;
    Ok(entity)
}

pub(super) async fn prepare_item(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    item: u32,
    count: u16,
    ordinal: u64,
) -> TestResult {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let at = owner
        .runtime
        .lock()
        .await
        .read_actor_position(admitted.runtime_actor.ok_or("actor")?)
        .map_err(debug)?
        .position();
    quest_world_callbacks::input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: Position {
                x: u16::try_from(at.x)?,
                y: u16::try_from(at.y)?,
                floor: -i8::try_from(at.floor)?,
            },
            item: format!("oteryn:item.tibia.i{item}"),
            count,
        },
        ordinal,
        true,
    )
    .await
}

pub(super) async fn drop_item(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    next: &mut u64,
    definition: &str,
) -> TestResult<[u8; 16]> {
    use crate::durability::item_loop_move::{LoopDestination, LoopGround, LoopMoveRequest};
    let item:Vec<u8>=sqlx::query_scalar("SELECT uuid_send(i.item_instance_id) FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c JOIN game_item_instances i ON i.item_instance_id=c.item WHERE i.definition_production_key=$3 AND i.lifecycle=1 ORDER BY i.item_instance_id LIMIT 1")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(definition).fetch_one(&h.pool).await?;
    let item: [u8; 16] = item.try_into().map_err(|_| "item id")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let (at, digest, frame) = {
        let runtime = owner.runtime.lock().await;
        (
            runtime
                .read_actor_position(admitted.runtime_actor.ok_or("actor")?)
                .map_err(debug)?
                .position(),
            runtime.content_pin().server_artifact_digest(),
            runtime.content_pin().frame_binding_digest(),
        )
    };
    let map = owner.bundle_map().ok_or("map")?;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let permit = owner.optional_spell_lane_permit().await.ok_or("lane")?;
    let result = owner
        .root
        .commit_item_loop_move(
            &permit,
            owner.character,
            owner.holder,
            &fence.item_fence(),
            crate::foundation::CommandRef::new(
                admitted.game_session_id,
                crate::foundation::CommandId::new(*next).map_err(debug)?,
            ),
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            LoopMoveRequest {
                item,
                count: None,
                pickup_cell: None,
                destination: LoopDestination::Ground(LoopGround {
                    spatial_position:
                        crate::durability::map_item_mint_audit::map_item_spatial_position(
                            u16::try_from(at.x)?,
                            u16::try_from(at.y)?,
                            -i8::try_from(at.floor)?,
                        ),
                    map_revision: crate::map::overlay::map_revision(map.overlay.base()),
                    content_revision: format!(
                        "sha256:{}",
                        digest
                            .iter()
                            .map(|b| format!("{b:02x}"))
                            .collect::<String>()
                    ),
                    placement_context: frame.to_vec(),
                }),
            },
        )
        .await
        .map_err(debug)?;
    *next += 1;
    assert!(result.is_ok(), "drop {definition}: {result:?}");
    Ok(item)
}

fn weekday_time(day: i64) -> i64 {
    // 10:00 CET, the Server Save that starts that Monday-based day.
    (4 + day) * 86_400_000 + 9 * 3_600_000
}

async fn weekday(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    day: i64,
) -> TestResult<EntityRef> {
    let now = weekday_time(day);
    owner.states.npc_conversations.test_rashid_utc_ms.store(now, std::sync::atomic::Ordering::Relaxed);
    owner.runtime.lock().await.rotate_rashid_at(now).map_err(debug)?;
    visit(owner, admitted, "oteryn:npc.rashid").await
}

async fn direct_talk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    npc: EntityRef,
    next: &mut u64,
    text: &str,
) -> TestResult<crate::gameplay_transport::npc_command::NpcTalkOutcome> {
    owner.clock_origin = owner.clock_origin.checked_sub(std::time::Duration::from_secs(2)).ok_or("clock")?;
    let reply = owner.npc_talk(
        admitted.runtime_actor.ok_or("actor")?,
        command(owner, admitted, *next).await?,
        NpcTalkIntent { npc_actor: npc, text: text.into() },
    ).await;
    *next += 1;
    Ok(reply)
}

async fn direct_reply(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    npc: EntityRef,
    next: &mut u64,
    text: &str,
) -> TestResult<Vec<String>> {
    let reply = direct_talk(owner, admitted, npc, next, text).await?;
    assert_eq!(reply.disposition, NpcIntentDisposition::Ok, "{text}");
    Ok(reply.conversation.map(|value| value.lines).unwrap_or_default())
}

async fn assert_cheese_decays(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    dropped: [u8; 16],
) -> TestResult {
    let schedules: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT p.duration_millis,p.expires_at_unix_ms-r.occurred_at,p.target_production_key
         FROM game_spell_item_temporal_schedules p
         JOIN game_reward_claim_mint_receipts r ON r.transaction_id=p.source_transaction_id
         JOIN game_quest_reward_sources s ON s.mint_transaction_id=r.transaction_id
         WHERE p.definition_production_key='oteryn:item.tibia.i169'
           AND p.item_instance_id=r.item_instance_id AND p.created_xact_id=s.created_xact_id",
    ).fetch_all(&h.pool).await?;
    assert_eq!(schedules, vec![(1_800_000, 1_800_000, "oteryn:item.tibia.i3120".into()); 2]);
    owner.drain_source_item_deadlines().await;
    assert_eq!(quantity(h, 169).await?, 1, "fresh cheese remains deliverable");
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    let due = sqlx::query(
        "UPDATE game_spell_item_temporal_schedules
         SET expires_at_unix_ms=floor(extract(epoch FROM statement_timestamp())*1000)::bigint-1
         WHERE definition_production_key='oteryn:item.tibia.i169'",
    ).execute(&mut *tx).await?;
    assert_eq!(due.rows_affected(), 2);
    tx.commit().await?;
    owner.states.spell_states.lock().await.next_item_deadline_pass_us = 0;
    owner.drain_source_item_deadlines().await;
    assert_eq!(quantity(h, 169).await?, 0);
    assert_eq!(quantity(h, 3120).await?, 1, "the carried wheel becomes mouldy cheese");
    let ground: String = sqlx::query_scalar(
        "SELECT i.definition_production_key FROM game_item_ground_locations g
         JOIN game_item_instances i USING(item_instance_id)
         WHERE g.item_instance_id=encode($1,'hex')::uuid",
    ).bind(dropped.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(ground, "oteryn:item.tibia.i3120", "moving a wheel keeps its deadline");
    Ok(())
}

async fn buy_sword(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    uzgod: EntityRef,
    next: &mut u64,
) -> TestResult {
    direct_reply(owner, admitted, uzgod, next, "hi").await?;
    for (keyword, quote) in [
        ("crimson sword", "I have no crimson sword for sale."),
        ("forge", "You want me to forge you one? Are you making fun of my work?"),
        ("no", "I'll forge one to order for 1000 gold. Do we have a deal?"),
        ("no", "I can cut corners and make a cheaper sword for 300 gold. Interested?"),
        ("no", "Bring three iron ores and 250 gold, and I'll forge a proper crimson sword. Deal?"),
    ] {
        assert_eq!(direct_reply(owner, admitted, uzgod, next, keyword).await?, [quote]);
        assert_eq!(stage(h).await?, 9, "a quote alone cannot advance the purchase");
        assert_eq!(gold(h).await?, 1800);
        assert_eq!(quantity(h, 5880).await?, 3);
    }
    assert_eq!(direct_reply(owner, admitted, uzgod, next, "yes").await?,
               ["That's a fair trade. Here's your crimson sword, fresh from the forge."]);
    Ok(())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    case: &str,
) -> TestResult {
    use crate::gameplay_transport::quest_log::{QuestLogContinuity, QuestLogLines, QuestLogState};
    use oteryn_gameplay_quests::quest::{
        loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
    };
    use oteryn_protocol_oteryn::quest_log::{QuestLogQuery, QuestLogView, decode_quest_log};

    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let journal = load_embedded_quest_log(&lowered)?.content;
    let quest_index = u32::try_from(
        journal
            .active()
            .quests()
            .iter()
            .position(|quest| quest.key == QUEST)
            .ok_or("Travelling Trader journal")?,
    )?;
    owner.quest_log_content = Some(QuestLogLines::new(journal).ok_or("journal line bounds")?);
    let model = crate::content::NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        crate::content::npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?
    .service_model_for_project()
    .map_err(debug)?;
    owner.states.chat.install_npc_talk(std::sync::Arc::new(
        crate::gameplay_transport::npc_talk::NpcTalkBook::from_model(&model),
    ));
    owner.states.chat.admit(
        admitted.game_session_id,
        "Travelling Hero",
        owner.owner_now(),
    );
    owner.states.chat.set_npc_service(admitted.game_session_id);
    let rashid = oteryn_gameplay_entities::rashid_schedule::destination_at(weekday_time(0)).placement;
    let placements = production_placements(rashid)?;
    owner
        .runtime
        .lock()
        .await
        .place_npcs(&NpcPlacementTable { npcs: placements }, |_| true, true)
        .map_err(debug)?;
    // Direct NPC dispatch receives the same native Character lease binding that
    // ordinary connection admission installs before a mutation can be selected.
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "native NPC lease fence")?
        .ok_or("native NPC lease fence")?;
    {
        let actor = admitted.runtime_actor.ok_or("actor")?;
        let mut runtime = owner.runtime.lock().await;
        runtime
            .bind_attacker_lease(
                actor,
                admitted.game_session_id,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                        .map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        let bound = runtime
            .bound_attacker_lease(actor, admitted.game_session_id)
            .map_err(debug)?;
        assert_eq!(
            bound.character_id().as_bytes(),
            fence.character_id.as_bytes()
        );
        assert_eq!(bound.generation(), fence.character_lease_generation);
    }
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(), &[3],
        ).ok_or("NPC capability")?;
    let mut next = admitted.continuity.next_command_id;
    // Direct custody setup and SELL owner proofs have their own command IDs;
    // only real wire commands advance the ingress continuation.
    let mut side_next = 3_000_000;
    let rashid = weekday(owner, admitted, 0).await?;
    let premium = owner.premium_coordinator;
    owner.premium_coordinator = None;
    talk(owner, admitted, rashid, &mut next,
        &["hi", "mission", "yes"], NpcIntentDisposition::Rejected).await?;
    assert_eq!(stage(h).await?, -1);
    owner.premium_coordinator = premium;
    assert!(
        owner.premium_gate(id(40)).await.premium_current(),
        "restored native Premium delivery must settle before the transaction-scoped quest gate"
    );
    // External carrying capacity comes from the ordinary XP owner; no quest track is seeded.
    super::questpc8_magic_sword_fixtures::raise_level(owner, admitted, 100, 201).await?;
    prepare_item(owner, admitted, 3364, 1, 209).await?;
    prepare_item(owner, admitted, 3364, 1, 208).await?;
    say(owner, admitted, rashid, &mut next, &["hi", "trade"]).await?;
    let early_sell = sell_intent(owner, rashid).await?;
    sell(owner, admitted, early_sell, side_next, false).await?;
    side_next += 1;
    assert_eq!(quantity(h, 3364).await?, 2);
    assert_eq!(gold(h).await?, 0);

    talk(owner, admitted, rashid, &mut next,
        &["hi", "mission", "yes"], NpcIntentDisposition::Rejected).await?;
    assert_eq!(stage(h).await?, -1, "missing trophy cannot advance");
    prepare_item(owner, admitted, 7397, 1, 210).await?;
    prepare_item(owner, admitted, 5880, 3, 211).await?;
    prepare_item(owner, admitted, 5929, 1, 212).await?;
    assert_eq!(
        quantity(h, 7397).await?,
        1,
        "the native trophy hand-in needs actual carried custody"
    );
    assert_eq!(quantity(h, 5880).await?, 3);
    assert_eq!(quantity(h, 5929).await?, 1);
    assert_eq!(stage(h).await?, -1);
    if case == "authored-trader-weekday" {
        let tuesday = weekday(owner, admitted, 1).await?;
        direct_reply(owner, admitted, tuesday, &mut side_next, "hi").await?;
        let offer = direct_talk(owner, admitted, tuesday, &mut side_next, "mission").await?;
        let confirmation = direct_talk(owner, admitted, tuesday, &mut side_next, "yes").await?;
        assert_eq!(stage(h).await?, -1, "Tuesday cannot advance Monday's trophy mission");
        assert_eq!(quantity(h, 7397).await?, 1);
        assert_eq!(offer.disposition, NpcIntentDisposition::Rejected);
        assert!(!confirmation.inventory_changed, "unavailable offers cannot authorize a hand-in");
        let monday = weekday(owner, admitted, 7).await?;
        say(owner, admitted, monday, &mut next, &["hi", "mission", "yes"]).await?;
        assert_eq!(stage(h).await?, 1, "Monday admits the trophy");
        return Ok(());
    }
    eprintln!("QUESTPC8_TRADER_FIRST_HANDIN trophy=1 ore=3 goldfish=1 native_premium_current=true");

    say(
        owner,
        admitted,
        rashid,
        &mut next,
        &["hi", "mission", "yes"],
    )
    .await?;
    assert_eq!(stage(h).await?, 1);
    assert_eq!(quantity(h, 7397).await?, 0);
    let briasol = visit(owner, admitted, "oteryn:npc.briasol").await?;
    say(owner, admitted, briasol, &mut next, &["hi", "fine vase"]).await?;
    assert_eq!(stage(h).await?, 1, "out-of-order vase offer cannot advance");
    let willard = visit(owner, admitted, "oteryn:npc.willard").await?;
    say(
        owner,
        admitted,
        willard,
        &mut next,
        &["hi", "package for rashid"],
    )
    .await?;
    assert_eq!(stage(h).await?, 2);
    let snake = visit(owner, admitted, "oteryn:npc.snake_eye").await?;
    say(
        owner,
        admitted,
        snake,
        &mut next,
        &["hi", "package for rashid"],
    )
    .await?;
    assert_eq!(stage(h).await?, 3);
    teleport(
        owner,
        admitted,
        MovementLocalPosition {
            x: 32660,
            y: 32192,
            floor: 8,
        },
    )
    .await?;
    let target = super::questpc8_authored_programmes_fixtures::object_target(
        owner,
        TilePos {
            x: 32661,
            y: 32192,
            floor: -8,
        },
        1,
    )?;
    let payload = oteryn_protocol_oteryn::world_object::encode_use_intent(&target).map_err(debug)?;
    let result = super::quest_world_callbacks_fixtures::wire(owner, admitted, next, 2, payload.clone()).await?;
    next = admitted.continuity.next_command_id;
    assert_eq!(oteryn_protocol_oteryn::world_object::decode_use_result(&result).map_err(debug)?, UseDisposition::Committed);
    assert_eq!(quantity(h, 145).await?, 1);
    assert_eq!(stage(h).await?, 4);
    let result = super::quest_world_callbacks_fixtures::wire(owner, admitted, next, 2, payload).await?;
    next = admitted.continuity.next_command_id;
    assert_ne!(oteryn_protocol_oteryn::world_object::decode_use_result(&result).map_err(debug)?, UseDisposition::Committed);
    assert_eq!(quantity(h, 145).await?, 1);
    let rashid = weekday(owner, admitted, 1).await?;
    say(owner, admitted, rashid, &mut next, &["hi", "package"]).await?;
    assert_eq!(stage(h).await?, 5);
    assert_eq!(quantity(h, 145).await?, 0);
    let miraia = visit(owner, admitted, "oteryn:npc.miraia").await?;
    if case == "authored-trader-prices" {
        direct_reply(owner, admitted, miraia, &mut side_next, "hi").await?;
        let quote = direct_reply(owner, admitted, miraia, &mut side_next, "scarab cheese").await?;
        assert_eq!(quote, ["Hold your breath! Shall I pack a wheel of scarab cheese for 100 gold?"]);
    }
    talk(owner, admitted, miraia, &mut next,
        &["hi", "scarab cheese", "yes"], NpcIntentDisposition::Rejected).await?;
    assert_eq!(stage(h).await?, 5);
    assert_eq!(fee_count(h).await?, 0);
    prepare_item(owner, admitted, 3035, 20, 213).await?;
    let slots:i64=sqlx::query_scalar("SELECT count(*) FROM game_item_container_entries WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    for ordinal in 0..20 - slots {
        prepare_item(owner, admitted, 5929, 1, 220 + u64::try_from(ordinal)?).await?;
    }
    talk(owner, admitted, miraia, &mut next,
        &["hi", "scarab cheese", "yes"], NpcIntentDisposition::Rejected).await?;
    assert_eq!(gold(h).await?, 2000, "full output rolls back fee");
    assert_eq!(fee_count(h).await?, 0);
    assert_eq!(stage(h).await?, 5);
    drop_item(owner, admitted, h, &mut side_next, "oteryn:item.tibia.i5929").await?;
    // Command replay belongs to ingress, before NPC topic selection. Exercise
    // the paid purchase and its duplicate on that production wire path.
    super::grizzly_npc_fixtures::wire::talk(
        owner,
        admitted,
        miraia,
        &[(next, "hi"), (next + 1, "scarab cheese"), (next + 2, "yes")],
    )
    .await?;
    next += 3;
    assert_eq!(gold(h).await?, 1900);
    assert_eq!(stage(h).await?, 6);
    assert_eq!(quantity(h, 169).await?, 1);
    assert_eq!(fee_count(h).await?, 1);
    let replay = next - 1;
    super::grizzly_npc_fixtures::wire::talk(owner, admitted, miraia, &[(replay, "yes")]).await?;
    assert_eq!(gold(h).await?, 1900);
    assert_eq!(fee_count(h).await?, 1);
    if case == "authored-trader-cheese" {
        drop_item(owner, admitted, h, &mut side_next, "oteryn:item.tibia.i5929").await?;
        let dropped = drop_item(owner, admitted, h, &mut side_next, "oteryn:item.tibia.i169").await?;
        say(owner, admitted, miraia, &mut next, &["hi", "scarab cheese", "yes"]).await?;
        assert_cheese_decays(owner, h, dropped).await?;
        return Ok(());
    }
    // Eating the quest food uses its normal debit. Miraia can sell a replacement without
    // advancing the route or bypassing the original price.
    let cheese = owner.active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", "oteryn:item.tibia.i169", "definition-r1"))
        .ok_or("cheese definition")?;
    let eaten = owner.use_item_by_definition(
        admitted.runtime_actor.ok_or("actor")?,
        command(owner, admitted, side_next).await?,
        cheese,
    ).await;
    side_next += 1;
    assert_eq!(eaten.disposition, UseDisposition::Committed);
    assert_eq!(quantity(h, 169).await?, 0);
    if case == "authored-trader-prices" {
        direct_reply(owner, admitted, miraia, &mut side_next, "hi").await?;
        assert_eq!(direct_reply(owner, admitted, miraia, &mut side_next, "scarab cheese").await?,
                   ["Need another wheel? A fresh scarab cheese costs 100 gold."]);
    }
    say(owner, admitted, miraia, &mut next, &["hi", "scarab cheese", "yes"]).await?;
    assert_eq!(stage(h).await?, 6);
    assert_eq!(quantity(h, 169).await?, 1);
    assert_eq!(gold(h).await?, 1800);
    assert_eq!(fee_count(h).await?, 2);
    // Leave room for source subsidy and later fee change; use the ordinary item-loop owner.
    drop_item(owner, admitted, h, &mut side_next, "oteryn:item.tibia.i5929").await?;
    drop_item(owner, admitted, h, &mut side_next, "oteryn:item.tibia.i5929").await?;
    let rashid = weekday(owner, admitted, 2).await?;
    say(owner, admitted, rashid, &mut next, &["hi", "cheese"]).await?;
    assert_eq!(stage(h).await?, 7);
    assert_eq!(quantity(h, 169).await?, 0);
    assert_eq!(gold(h).await?, 2800);
    let briasol = visit(owner, admitted, "oteryn:npc.briasol").await?;
    if case == "authored-trader-prices" {
        direct_reply(owner, admitted, briasol, &mut side_next, "hi").await?;
        assert_eq!(direct_reply(owner, admitted, briasol, &mut side_next, "fine vase").await?, [
            "Make a space in your backpack. This vase shatters if it hits the floor.",
            "Shall I pack the fine vase for you for 1000 gold?",
        ]);
    }
    say(
        owner,
        admitted,
        briasol,
        &mut next,
        &["hi", "fine vase", "yes"],
    )
    .await?;
    assert_eq!(stage(h).await?, 8);
    assert_eq!(quantity(h, 227).await?, 1);
    assert_eq!(gold(h).await?, 1800);
    if case == "authored-trader-vase" {
        let item = drop_item(owner, admitted, h, &mut side_next, "oteryn:item.tibia.i227").await?;
        let state: (i16, i64, bool) = sqlx::query_as(
            "SELECT lifecycle,quantity,EXISTS(SELECT 1 FROM game_item_ground_locations g
             WHERE g.item_instance_id=i.item_instance_id)
             FROM game_item_instances i WHERE item_instance_id=encode($1,'hex')::uuid",
        ).bind(item.as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(state, (2, 0, false), "a dropped fine vase shatters");
        say(owner, admitted, briasol, &mut next, &["hi", "fine vase", "yes"]).await?;
        assert_eq!(stage(h).await?, 8);
        assert_eq!(quantity(h, 227).await?, 1, "Briasol can replace a broken vase");
        assert_eq!(gold(h).await?, 800, "the replacement costs another 1000 gold");
        vase::rearrange(owner, admitted, h, side_next).await?;
        return Ok(());
    }
    let rashid = weekday(owner, admitted, 3).await?;
    say(owner, admitted, rashid, &mut next, &["hi", "vase"]).await?;
    assert_eq!(stage(h).await?, 9);
    assert_eq!(quantity(h, 227).await?, 0);
    let uzgod = visit(owner, admitted, "oteryn:npc.uzgod").await?;
    buy_sword(owner, admitted, h, uzgod, &mut side_next).await?;
    assert_eq!(stage(h).await?, 10);
    assert_eq!(quantity(h, 5880).await?, 0);
    assert_eq!(quantity(h, 7385).await?, 1);
    assert_eq!(gold(h).await?, 1550);
    if case == "authored-trader-prices" {
        return Ok(());
    }
    let rashid = weekday(owner, admitted, 4).await?;
    say(owner, admitted, rashid, &mut next, &["hi", "sword"]).await?;
    assert_eq!(stage(h).await?, 11);
    assert_eq!(quantity(h, 7385).await?, 0);
    let rashid = weekday(owner, admitted, 5).await?;
    let fish = quantity(h, 5929).await?;
    say(owner, admitted, rashid, &mut next, &["goldfish"]).await?;
    assert_eq!(stage(h).await?, 12);
    assert_eq!(quantity(h, 5929).await?, fish - 1);
    let rashid = weekday(owner, admitted, 6).await?;
    say(owner, admitted, rashid, &mut next, &["mission"]).await?;
    let recognition_command = next - 1;
    owner.states.quest_sessions.lock().map_err(debug)?.remove(&admitted.game_session_id);
    owner.admit_quest_session(admitted).await;
    // Replay while the protocol still retains the outcome; later shop commands
    // may expire it. The cold QuestState must not cause a second recognition.
    super::grizzly_npc_fixtures::wire::talk(owner, admitted, rashid, &[(recognition_command, "mission")]).await?;
    assert_eq!(stage(h).await?, 13);
    let done:bool=sqlx::query_scalar("SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2").bind(id(41).as_slice()).bind(QUEST).fetch_one(&h.pool).await?;
    assert!(done);
    let achievement:i64=sqlx::query_scalar("SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/recognised_trader'").fetch_one(&h.pool).await?;
    assert_eq!(achievement, 1);
    assert_eq!(fee_count(h).await?, 4);
    let exact: Vec<i64> = sqlx::query_scalar(
        "SELECT fee_gold_units FROM game_quest_reward_fees ORDER BY fee_gold_units",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(exact, [100, 100, 250, 1000]);
    say(owner, admitted, rashid, &mut next, &["hi", "trade"]).await?;
    let sale = sell_intent(owner, rashid).await?;
    let sale_command = side_next;
    side_next += 1;
    sell(owner, admitted, sale, sale_command, true).await?;
    assert_eq!(quantity(h, 3364).await?, 1);
    assert_eq!(gold(h).await?, 31550);
    sell(owner, admitted, sale, sale_command, true).await?;
    assert_eq!(
        gold(h).await?,
        31550,
        "replayed SELL cannot mint payout twice"
    );
    let trades: i64 = sqlx::query_scalar("SELECT count(*) FROM game_npc_trades")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(trades, 1);
    owner
        .states
        .quest_sessions
        .lock()
        .map_err(debug)?
        .remove(&admitted.game_session_id);
    owner.admit_quest_session(admitted).await;
    // Reload again after the first sale: trading eligibility is durable rather
    // than a remembered dialogue or shop window.
    assert_eq!(stage(h).await?, 13);
    assert_eq!(gold(h).await?, 31550);
    assert_eq!(fee_count(h).await?, 4);
    say(owner, admitted, rashid, &mut next, &["hi", "trade"]).await?;
    sell(
        owner,
        admitted,
        sell_intent(owner, rashid).await?,
        side_next,
        true,
    )
    .await?;
    assert_eq!(quantity(h, 3364).await?, 0);
    assert_eq!(gold(h).await?, 61550);
    let trades: i64 = sqlx::query_scalar("SELECT count(*) FROM game_npc_trades")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(trades, 2, "cold session retains native trading eligibility");
    let journal = owner
        .observe_quest_log(
            admitted.runtime_actor.ok_or("trader")?,
            admitted.game_session_id,
            None,
        )
        .await;
    let mut continuity = QuestLogContinuity::FRESH;
    let delta = QuestLogState::default()
        .query(
            &mut continuity,
            &QuestLogQuery::Quest { quest_index },
            journal,
        )
        .ok_or("Rashid journal after reload")?
        .map_err(debug)?;
    let Some(QuestLogView::Line(line)) = decode_quest_log(&delta.payload).map_err(debug)?.view else {
        return Err("Rashid quest line".into());
    };
    assert!(line.completed);
    assert_eq!(line.missions.len(), 7);
    assert!(line.missions.iter().all(|mission| mission.done));
    eprintln!(
        "POSTGRES_CASE_COMPLETED questpc8_trader six_legs exact_fees premium atomic_full_output cold_replay"
    );
    Ok(())
}
