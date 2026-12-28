//! Four different measurements, then Sinclair's highest reward through live commands.
use super::fixture::{Harness, debug, id, run};
use super::quest_world_callbacks_fixtures::scenario::install_rooms;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::starter_grant::StarterTemplate;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, NodeId};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::loader::load_embedded_quest_state;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use std::{num::NonZeroU64, sync::Arc, time::Instant};

use crate::map::{overlay::TilePos, view::MapFacts};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt as _;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};

use super::explorer_society_journey_fixtures::{conversation, relocate};
use super::questpc7_ferumbras_fixtures::value;
use super::{AdmittedSession, ComposedFreshAdmission};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;

const NAME: &str = "spirithunters_full_journey";
const TRACK: &str = "oteryn:quest-progress/quest/u8_7/spirit_hunters/";

#[test]
fn spirithunters_full_journey() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, journey);
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn placement(key: &str) -> TestResult<Position> {
    let row = super::npc_placement_fixtures::published(key)?.ok_or("NPC placement")?;
    let mut at: Position = serde_json::from_value(row["cell"].clone())?;
    at.floor = -at.floor;
    Ok(at)
}

fn journey() -> TestResult {
    run(async |admin| {
        let h = Harness::create_quest_reward(admin, "spirithunters", true).await?;
        let result = exercise(&h).await;
        h.cleanup().await?;
        result
    })
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let world_id = deps.admitted.world_id;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native policies")?;

    let rewards = oteryn_gameplay_quests::quest::reward_callbacks::load()?;
    let reward = |name: &str| {
        rewards
            .iter()
            .find(|c| c.key == format!("oteryn:quest-reward/spirithunters/{name}"))
            .ok_or("reward")
    };
    let issue = reward("issue-meter")?;
    let keys = [issue.npc.as_str(), reward("issue-cage")?.npc.as_str()];
    let positions = [placement(keys[0])?, placement(keys[1])?];
    let start = Position {
        x: positions[0].x - 1,
        ..positions[0]
    };
    // Use the surface graveyard identified by the walkthrough. The same meter
    // also matches other tombstones on the floor above.
    let marker = issue.map_mark.as_ref().ok_or("graveyard marker")?.position;
    let graves: Vec<_> = oteryn_gameplay_quests::quest::world_callbacks::embedded_callbacks()?
        .iter()
        .filter(|c| {
            c.quest == issue.quest && c.selector.position.is_some_and(|p| p.floor == marker.floor)
        })
        .collect();
    let mut patches = positions
        .map(|p| (p.x - 3, p.y - 3, p.x + 3, p.y + 3, p.floor))
        .to_vec();
    let mut area = (marker.x, marker.y, marker.x, marker.y, marker.floor);
    for callback in &graves {
        let p = grave(callback)?;
        assert_eq!(p.floor, marker.floor);
        area.0 = area.0.min(p.x);
        area.1 = area.1.min(p.y);
        area.2 = area.2.max(p.x);
        area.3 = area.3.max(p.y);
    }
    patches.push((area.0 - 3, area.1 - 3, area.2 + 3, area.3 + 3, marker.floor));
    let world = super::questpc8_native_slice::world_with_production_items(
        native,
        &patches,
        &[5993, 4094, 9001, 9002, 11675, 11676],
        TilePos {
            x: start.x,
            y: start.y,
            floor: start.floor,
        },
    )?;
    let mut stops = Vec::new();
    for callback in graves {
        let stone = grave(callback)?;
        let spawn = callback
            .effects
            .actor_relative_spawn
            .as_ref()
            .ok_or("grave spawn")?;
        let open = |at: Position| {
            world.enterable(TilePos {
                x: at.x,
                y: at.y,
                floor: at.floor,
            })
        };
        let approach = [(1, -1), (1, 1), (1, 0), (0, -1), (0, 1), (-1, -1), (-1, 1)]
            .into_iter()
            .map(|(dx, dy)| Position {
                x: stone.x.saturating_add_signed(dx),
                y: stone.y.saturating_add_signed(dy),
                ..stone
            })
            .find(|p| {
                open(*p)
                    && spawn.resolve(*p).is_some_and(open)
                    && (!matches!(stops.len(), 0 | 3)
                        || open(Position {
                            x: p.x + 1,
                            y: p.y + 1,
                            ..*p
                        }))
            });
        if let Some(at) = approach {
            stops.push((callback, at));
            if stops.len() == 4 {
                break;
            }
        }
    }
    assert_eq!(
        stops.len(),
        4,
        "four graves need room for the player and slime"
    );
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(world_id);
    let entry = crate::content::NativeEntryStart {
        x: start.x.into(),
        y: start.y.into(),
        floor: -i16::from(start.floor),
    };
    let room = activated
        .qualified_room()
        .bundle_view(cells.clone(), frame, world.map_revision_digest(), entry)
        .ok_or("Spirithunters room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (entry.x, entry.y, entry.floor),
    );
    let mut admitted = deps.admitted;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world_id,
        admitted.channel_id,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        16,
        pin,
    )
    .map_err(debug)?;
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(
            deps.actor,
            super::quest_world_callbacks_fixtures::local(start),
        )
        .map_err(debug)?;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?
            .0;
    runtime
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            current.current_character_lease(),
        )
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);

    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(generation.identity().server_artifact_digest().as_slice())
                .bind(generation.identity().client_artifact_digest().as_slice())
                .bind(frame.as_slice()).execute(&h.pool).await?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence,
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    let starter = StarterTemplate {
        definition: TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i2854".into(),
            revision_ref: "definition-r1".into(),
        },
        ..StarterTemplate::main()
    };
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence,
            &NativeItemWeights(native),
            &starter,
        )
        .await
        .map_err(debug)?;
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let catalogue = Arc::new(
        load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.premium_coordinator = Some(&premium);
    owner.quest_catalogue = Some(catalogue);
    owner.movement_cells = (&cells).into();
    install_rooms(&mut owner, &room, true);
    owner.admit_premium(id(40), admitted.game_session_id);
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;

    let contacts =
        super::classic_quests_fixtures::install_positions(&owner, &admitted, keys, positions)
            .await?;
    Box::pin(play(
        &mut owner,
        &mut admitted,
        h,
        contacts,
        start,
        positions[1],
        &stops,
    ))
    .await?;
    let marks: Vec<(i32, i32, i16)> = sqlx::query_as(
        "SELECT x,y,floor FROM game_character_quest_map_marks
         WHERE quest_key=$1 AND character_id=encode($2,'hex')::uuid",
    )
    .bind(&issue.quest)
    .bind(id(41).as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        marks,
        [(
            i32::from(marker.x),
            i32::from(marker.y),
            i16::from(marker.floor)
        )]
    );
    Ok(())
}

fn grave(callback: &Callback) -> TestResult<Position> {
    callback
        .selector
        .position
        .ok_or_else(|| "grave selector".into())
}

async fn device(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    session: &mut AdmittedSession,
    source: &str,
    target: MapUseTarget,
    body: Option<(Position, u16)>,
) -> TestResult<UseDisposition> {
    super::explorer_society_journey_fixtures::allow_next_action(owner)?;
    let index = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .ok_or("native Item index")?;
    let reference = |key| {
        index
            .definition_ref("Item", key, "definition-r1")
            .ok_or("Item reference")
    };
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(target),
        use_with_position: None,
    })
    .map_err(debug)?;
    use super::item_craft_fixtures::{ExchangeOperands, SelectedTarget, exchange_with_operands};
    // Wait for the command result before closing the client. Resolve both
    // handles from this connection's snapshot, including the exact corpse tile.
    let selected_target = body.map(|(position, appearance)| {
        let at = super::quest_world_callbacks_fixtures::local(position);
        SelectedTarget::OnMap(at.x, at.y, at.floor, appearance)
    });
    let (next, result, _) = exchange_with_operands(
        owner,
        *session,
        session.continuity.next_command_id,
        &payload,
        ExchangeOperands {
            current_source: Some(reference(source)?),
            selected_target,
            ..Default::default()
        },
    )
    .await?;
    *session = next;
    Ok(result)
}

async fn rewards(h: &Harness) -> TestResult<(i64, i64, i64, i64, i64, i64)> {
    Ok(sqlx::query_as("SELECT
 (SELECT total_experience FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid),
 coalesce(sum(i.quantity) FILTER (WHERE i.definition_production_key='oteryn:item.tibia.i3035'),0)::bigint,
 coalesce(sum(i.quantity) FILTER (WHERE i.definition_production_key='oteryn:item.tibia.i4049'),0)::bigint,
 coalesce(sum(i.quantity) FILTER (WHERE i.definition_production_key='oteryn:item.tibia.i4050'),0)::bigint,
 (SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/guinea_pig'),
 (SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/afraid_of_no_ghost')
 FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
 JOIN game_item_instances i ON i.item_instance_id=c.item AND i.lifecycle=1")
 .bind(id(41).as_slice()).bind(id(42).as_slice()).fetch_one(&h.pool).await?)
}

async fn stage(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    quest: &str,
    expected: i64,
) -> TestResult {
    let state = owner
        .root
        .read_character_quest_state(
            owner.character,
            crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?,
        )
        .await
        .map_err(debug)?;
    assert_eq!(
        state.tracks().get(&format!("{TRACK}mission01")),
        Some(&expected)
    );
    assert_eq!(
        state.states().get(quest).is_some_and(|s| s.completed),
        expected == 6
    );
    Ok(())
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    session: &mut AdmittedSession,
    h: &Harness,
    [spectulus, sinclair]: [oteryn_protocol_oteryn::world_spatial_entities::EntityRef; 2],
    start: Position,
    sinclair_at: Position,
    stops: &[(&Callback, Position)],
) -> TestResult {
    let &(first, approach) = stops.first().ok_or("grave")?;
    let quest = &first.quest;
    let (xp, 0, 0, 0, 0, 0) = rewards(h).await? else {
        return Err("expected fresh inventory".into());
    };
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    session.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            &offered,
            &[3, 4, 6, 11, 12, 13, 15, 16, 17, 18],
        )
        .ok_or("quest USE and dialogue capabilities")?;
    assert_eq!(
        conversation(
            owner,
            session,
            spectulus,
            &[
                "hi",
                "research",
                "yes",
                "yes",
                "yes",
                "collective apparitions",
                "yes",
                "research",
                "yes",
            ]
        )
        .await?,
        NpcIntentDisposition::Ok
    );

    stage(owner, quest, 1).await?;
    assert_eq!(rewards(h).await?, (xp, 0, 1, 0, 0, 0));
    owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("grave creature policies")?
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;

    let mut visited = std::collections::BTreeSet::new();
    relocate(owner, session, approach).await?;
    for &(callback, approach) in stops {
        let grave = grave(callback)?;
        assert!(visited.insert(grave));
        super::desert_earned_route_fixtures::walk_to(owner, session, approach).await?;
        let map = owner.bundle_map().ok_or("bundle")?;
        let placement_key = crate::map::view::placement_key(
            TilePos {
                x: grave.x,
                y: grave.y,
                floor: grave.floor,
            },
            u8::try_from(callback.selector.ordinal.ok_or("grave ordinal")?)?,
        )
        .ok_or("grave placement")?;
        let mut placement = map.overlay.base().digest().to_vec();
        placement.extend_from_slice(&placement_key.to_be_bytes());
        let meter = callback.item_on_target.as_ref().ok_or("meter")?;
        let spawn = callback
            .effects
            .actor_relative_spawn
            .as_ref()
            .ok_or("relative spawn")?;
        let at = super::quest_world_callbacks_fixtures::local(
            spawn.resolve(approach).ok_or("spawn offset")?,
        );
        let target = WorldObjectTarget {
            placement,
            expected_revision: owner
                .bundle_map()
                .ok_or("bundle")?
                .facts
                .object_revision(placement_key),
        };
        assert_eq!(
            device(
                owner,
                session,
                &meter.item,
                MapUseTarget::Object(target),
                None
            )
            .await?,
            UseDisposition::Committed
        );

        assert_eq!(
            value(owner, session, &format!("{TRACK}tomb_use")).await?,
            i64::try_from(visited.len())?
        );
        let runtime = owner.runtime.lock().await;
        let creatures = runtime.positioned_melee_census().map_err(debug)?;
        assert_eq!(
            creatures
                .iter()
                .filter(|(_, position, session)| session.is_none() && position.position() == at)
                .count(),
            1
        );
    }
    assert_eq!(visited.len(), 4);
    relocate(owner, session, start).await?;
    assert_eq!(
        conversation(owner, session, spectulus, &["hi", "research", "yes"]).await?,
        NpcIntentDisposition::Ok
    );

    stage(owner, quest, 2).await?;
    assert_eq!(rewards(h).await?, (xp + 500, 5, 1, 0, 0, 0));
    assert_eq!(
        conversation(owner, session, spectulus, &["hi", "research"]).await?,
        NpcIntentDisposition::Ok
    );
    let sinclair_side = Position {
        y: sinclair_at.y - 1,
        ..sinclair_at
    };
    relocate(owner, session, sinclair_side).await?;
    assert_eq!(
        conversation(owner, session, sinclair, &["hi", "mission", "yes", "yes"]).await?,
        NpcIntentDisposition::Ok
    );

    stage(owner, quest, 3).await?;
    assert_eq!(rewards(h).await?, (xp + 500, 5, 1, 1, 0, 0));
    let cage = "oteryn:item.tibia.i4050";
    let reference = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .and_then(|index| index.definition_ref("Item", cage, "definition-r1"))
        .ok_or("spirit cage reference")?;
    let at = super::quest_world_callbacks_fixtures::local(sinclair_side);
    use oteryn_protocol_oteryn::item_view::{
        CAPABILITY_ITEM_STACK_COUNT_V1, ItemMoveOutcome, WorldTilePosition,
    };
    let original = session.continuity.selected_capabilities;
    session.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 12, 14, 15, 18, CAPABILITY_ITEM_STACK_COUNT_V1],
        )
        .ok_or("cage drop capabilities")?;
    super::explorer_society_journey_fixtures::allow_next_action(owner)?;
    let (next, outcome, _) = super::map_seed_planting_fixtures::drop_exchange_at(
        owner,
        *session,
        session.continuity.next_command_id,
        None,
        reference,
        1,
        false,
        WorldTilePosition {
            x: at.x,
            y: at.y,
            floor: at.floor,
        },
    )
    .await?;
    *session = next;
    session.continuity.selected_capabilities = original;
    assert_eq!(outcome, Some(ItemMoveOutcome::Moved));
    assert_eq!(rewards(h).await?, (xp + 500, 5, 1, 0, 0, 0));
    assert_eq!(
        conversation(owner, session, sinclair, &["hi", "lose"]).await?,
        NpcIntentDisposition::Ok
    );
    assert_eq!(rewards(h).await?, (xp + 500, 5, 1, 1, 0, 0));
    let _ = conversation(owner, session, sinclair, &["hi", "lose"]).await?;
    assert_eq!(rewards(h).await?, (xp + 500, 5, 1, 1, 0, 0));
    stage(owner, quest, 3).await?;
    relocate(owner, session, approach).await?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, session).await?;
    let body_at = Position {
        x: approach.x + 1,
        y: approach.y + 1,
        ..approach
    };
    let ghost = 5993;
    let sample = MapUseTarget::Item(NonZeroU64::MIN);
    super::questpc7_goblin_fixtures::stalker_death(
        owner,
        session,
        "oteryn:creature.ghost",
        body_at,
        91_000,
    )
    .await?;
    assert_eq!(
        device(owner, session, cage, sample.clone(), Some((body_at, ghost))).await?,
        UseDisposition::Committed
    );

    assert_eq!(
        value(owner, session, &format!("{TRACK}charm_use")).await?,
        1
    );
    let ghost_xp = rewards(h).await?.0;
    relocate(owner, session, sinclair_side).await?;
    assert_eq!(
        conversation(owner, session, sinclair, &["hi", "mission", "yes"]).await?,
        NpcIntentDisposition::Ok
    );
    stage(owner, quest, 4).await?;
    assert_eq!(rewards(h).await?, (ghost_xp + 500, 5, 1, 1, 1, 0));
    assert_eq!(
        conversation(owner, session, sinclair, &["hi", "research", "yes"]).await?,
        NpcIntentDisposition::Ok
    );
    stage(owner, quest, 5).await?;
    // Keep the refused corpse away from the later sample pile so USE
    // cannot accidentally select an old body with the same appearance.
    let &(_, early_at) = stops.last().ok_or("last grave")?;
    relocate(owner, session, early_at).await?;
    let early_body = Position {
        x: early_at.x + 1,
        y: early_at.y + 1,
        ..early_at
    };
    // The cage must refuse a Nightstalker before five Ghosts.
    super::questpc7_goblin_fixtures::stalker_death(
        owner,
        session,
        "oteryn:creature.nightstalker",
        early_body,
        91_001,
    )
    .await?;
    let early = device(
        owner,
        session,
        cage,
        sample.clone(),
        Some((early_body, 9001)),
    )
    .await?;
    assert_ne!(early, UseDisposition::Committed);
    relocate(owner, session, approach).await?;
    for (species, appearance, initial) in [
        ("oteryn:creature.ghost", ghost, 91_010),
        ("oteryn:creature.nightstalker", 9001, 91_020),
        ("oteryn:creature.souleater", 11675, 91_030),
    ] {
        for command in initial..initial + 5 {
            super::questpc7_goblin_fixtures::stalker_death(
                owner, session, species, body_at, command,
            )
            .await?;
            assert_eq!(
                device(
                    owner,
                    session,
                    cage,
                    sample.clone(),
                    Some((body_at, appearance))
                )
                .await?,
                UseDisposition::Committed
            );
            let kind = species.strip_prefix("oteryn:creature.").ok_or("species")?;
            assert_eq!(
                value(owner, session, &format!("{TRACK}{kind}_use")).await?,
                i64::try_from(command - initial + 1)?
            );
        }
    }

    relocate(owner, session, sinclair_side).await?;
    let before = rewards(h).await?;
    let report = ["hi", "research", "yes", "yes"];
    assert_eq!(
        conversation(owner, session, sinclair, &report).await?,
        NpcIntentDisposition::Ok
    );
    stage(owner, quest, 6).await?;
    let after = rewards(h).await?;
    assert_eq!(before.5, 0);
    assert_eq!(after, (before.0 + 10000, before.1 + 60, 1, 1, 1, 1));
    // The NPC can acknowledge speech, but must not settle another claim.
    for word in report {
        let _ = conversation(owner, session, sinclair, &[word]).await?;
    }
    let claims: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1
         AND transition_key='oteryn:quest-reward/spirithunters/report-fieldwork'",
    )
    .bind(quest)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(claims, 1);
    stage(owner, quest, 6).await?;
    assert_eq!(rewards(h).await?, after);

    let samples: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_quest_corpse_samples WHERE decay_transaction_id IS NOT NULL",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(samples, 16);
    Ok(())
}
