//! Probe the missing opening, then exercise the independently reachable reward callbacks.
//! Start west of the ingots with Premium, a Fire Bug and raid paper, without saved progress.
use super::fixture::{Harness, debug, id};
use super::quest_world_callbacks_fixtures::{callback, local};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
    quest_log::QuestLogLines,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use crate::map::view::MapFacts;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
    world_callbacks::Callback,
};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use std::{sync::Arc, time::Instant};

const NAME: &str = "treasure_hunt_caches";

#[test]
fn treasure_hunt_both_caches_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack(256 << 20, scenario);
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn scenario(admin: String) -> TestResult {
    super::reset();
    let h = Harness::create_quest_reward(admin, NAME, true).await?;
    let admission = super::prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        world_id,
        "content-1",
    )?;
    let generation = controller.active().ok_or("active content generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let ingots = callback("m09-treasure-ingots")?;
    let telescope = callback("m09-treasure-telescope")?;
    assert_eq!(ingots.quest, telescope.quest);
    let chest = ingots.selector.position.ok_or("ingots")?;
    // The west neighbour contains wall 4461. Enter on the walkable east side.
    let entry_x = i32::from(chest.x) + 1;
    let north = telescope.selector.position.ok_or("telescope")?;
    let sectors = [(chest.x, chest.y), (north.x, north.y)];
    let world = super::qc_pinned_world::world_near(native, &sectors)?;
    let cells = world
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(world_id);
    let content_pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (entry_x, i32::from(chest.y), -i16::from(chest.floor)),
    );
    let mut deps = Dependencies::with_content_and_capacity(
        content_pin,
        pin.qualified_room().clone(),
        native.spell_book().clone(),
        32,
    )?;
    deps.combat_room = Some(
        pin.qualified_room()
            .bundle_view(
                cells.clone(),
                frame,
                world.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: entry_x,
                    y: i32::from(chest.y),
                    floor: -i16::from(chest.floor),
                },
            )
            .ok_or("source combat room")?,
    );
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    let source = load_embedded_quest_state("content-1").map_err(debug)?;
    let journal = load_embedded_quest_log(&source)?;
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.premium_coordinator = Some(&premium);
    owner.quest_catalogue = Some(Arc::new(source.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(journal.content).ok_or("Quest Log bounds")?);
    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(deps.actor, session, current.current_character_lease())
            .map_err(debug)?;
    }
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 13, 15, 16, 18])
            .ok_or("quest capabilities")?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("fresh quest fence")?;
    admitted.item_fence = Some(fence.item_fence());
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            admission.operation(),
        )
        .await
        .map_err(debug)?;
    super::item_look_fixtures::seed_main_backpack(&h, &[(BUG, 1), (PAPER, 1)]).await?;
    owner.admit_premium(id(40), session);
    assert!(owner.session_premium_gate(session).await.premium_current());
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    let result = play(&mut owner, &mut admitted, &h, &ingots, &telescope).await;
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await?;
    result
}

fn target(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    cache: &Callback,
) -> TestResult<WorldObjectTarget> {
    let p = cache.selector.position.ok_or("chest position")?;
    let map = owner.bundle_map().ok_or("active world")?;
    let tile = map
        .overlay
        .base()
        .tile(p.x, p.y, p.floor)
        .ok_or("chest tile")?;
    let ordinal = super::qc_pinned_world::ordinal(
        tile,
        cache.selector.appearance.ok_or("chest appearance")?,
        None,
    )?;
    let key = oteryn_world_bundle::bundle::placement_key(p.floor, p.x, p.y, ordinal)
        .ok_or("chest placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend(key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    ingots: &Callback,
    telescope: &Callback,
) -> TestResult {
    use super::annihilator_route_fixtures::use_target;
    opening(owner, admitted).await?;
    check(h, ingots, telescope, false, false).await?;
    let south = target(owner, ingots)?;
    let north = target(owner, telescope)?;
    // The other cache is out of reach. Neither cache requires a particular claim order.
    // Wire USE auto-walks on this floor. Check TooFar before that approach.
    super::annihilator_route_fixtures::refuse_distant_use(owner, admitted, &north).await?;
    check(h, ingots, telescope, false, false).await?;
    assert_eq!(
        use_target(owner, admitted, &south).await?,
        UseDisposition::Committed
    );
    check(h, ingots, telescope, true, false).await?;
    assert_eq!(
        use_target(owner, admitted, &south).await?,
        UseDisposition::Rejected
    );
    check(h, ingots, telescope, true, false).await?;
    super::desert_earned_route_fixtures::walk_to_adjacent(
        owner,
        admitted,
        local(telescope.selector.position.ok_or("telescope")?),
    )
    .await?;
    assert_eq!(
        use_target(owner, admitted, &north).await?,
        UseDisposition::Committed
    );
    check(h, ingots, telescope, true, true).await?;
    assert_eq!(
        use_target(owner, admitted, &north).await?,
        UseDisposition::Rejected
    );
    check(h, ingots, telescope, true, true).await
}

async fn check(
    h: &Harness,
    ingots: &Callback,
    telescope: &Callback,
    got_gold: bool,
    finished: bool,
) -> TestResult {
    let mut expected_tracks = Vec::new();
    let mut expected_rewards = Vec::new();
    for (cache, claimed) in [(ingots, got_gold), (telescope, finished)] {
        if claimed {
            let [track] = cache.storage.as_slice() else {
                return Err("one track per chest".into());
            };
            let reward = cache.effects.item_reward.as_ref().ok_or("cache reward")?;
            expected_tracks.push((track.track.clone(), track.set));
            expected_rewards.push((
                cache.key.clone(),
                reward.item.clone(),
                i64::from(reward.count),
            ));
        }
    }
    let tracks: Vec<(String, i64)> = sqlx::query_as(
        "SELECT track_key,value FROM game_character_quest_tracks
        WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 ORDER BY track_key",
    )
    .bind(id(41).as_slice())
    .bind(&ingots.quest)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(tracks, expected_tracks);
    let complete: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_quest_states
        WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 AND completed_character_revision IS NOT NULL)")
        .bind(id(41).as_slice()).bind(&ingots.quest).fetch_one(&h.pool).await?;
    assert_eq!(complete, finished);
    let rewards: Vec<(String,String,i64)> = sqlx::query_as("SELECT r.claim_production_key,i.definition_production_key,i.quantity::bigint
        FROM game_reward_claim_mint_receipts r JOIN game_item_instances i USING(item_instance_id)
        WHERE r.character_id=encode($1,'hex')::uuid AND i.lifecycle=1 ORDER BY r.claim_production_key")
        .bind(id(41).as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(rewards, expected_rewards);
    Ok(())
}

// Stage s1, Treasure Hunt Quest in quests-00200-00299.json.
const BUG: &str = "oteryn:item.tibia.i5467";
const PAPER: &str = "oteryn:item.tibia.i9185";

async fn opening(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use super::e2e_eqp_wire::{disconnected, read_result, read_snapshot_body, send_command};
    use oteryn_protocol_oteryn::{self as wire, item_view, world_object::*};
    let index = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .ok_or("item catalogue")?;
    let generation = admitted.continuity.connection_generation;
    let command = admitted.continuity.next_command_id;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = super::quest_world_callbacks_fixtures::boxed_quest_connection(
        &mut server,
        *admitted,
        owner,
    );
    let playing = async move {
        let body = read_snapshot_body(&mut client, generation).await?;
        let domains = wire::decode_snapshot_body(&body)?;
        let inventory = domains
            .iter()
            .find(|d| d.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY)
            .ok_or("inventory")?;
        let bag = item_view::decode_character_inventory_with_equip_drop(inventory.payload, false)
            .map_err(debug)?;
        let handle = |key: &str| {
            let reference = index.definition_ref("Item", key, "definition-r1")?;
            bag.entries
                .iter()
                .find(|entry| entry.item_definition_ref == reference)
                .map(|entry| entry.handle)
        };
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(handle(BUG).ok_or("Fire Bug")?),
            use_with_map_item: Some(MapUseTarget::Item(
                handle(PAPER).ok_or("Very Old Piece of Paper")?,
            )),
            use_with: None,
            use_with_position: None,
        })
        .map_err(debug)?;
        send_command(
            &mut client,
            generation,
            command,
            COMMAND_TYPE_USE_INTENT,
            &payload,
        )
        .await?;
        read_result(
            &mut client,
            generation,
            command,
            wire::CommandStatus::Accepted,
        )
        .await
    };
    let (end, reply) = tokio::join!(serving, playing);
    // The current slice stops here. Once s1 is bound, continue with Wyrdin.
    assert_eq!(
        decode_use_result(&reply?).map_err(debug)?,
        UseDisposition::NothingToUse
    );
    *admitted = disconnected(end, "Fire Bug on paper")?;
    Ok(())
}
