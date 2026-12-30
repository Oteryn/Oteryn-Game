use super::fixture::{Harness, debug, id, run};
use super::npc_paid_travel_fixtures::talk;
use super::quest_command_wire_fixtures::wire;
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::content::{NativeEntryStart, NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::foundation::{
    ChannelContentPin, MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority,
};
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use oteryn_protocol_oteryn::world_spatial::{
    StepDirection, StepDisposition, decode_step_result, encode_step_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use serde_json::Value;
use std::sync::Arc;

const NAME: &str = "plate_armor_quest";

#[test]
fn plate_armor_full_journey() -> TestResult {
    if super::fixture::configured_admin()?.is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    let result = super::scenario_thread::run_with_stack(NAME, 256 << 20, scenario);
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn scenario() -> TestResult {
    let quests: Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/definitions/quests-00000-00099.json"
    ))?;
    let key = format!("oteryn:quest.{NAME}");
    let quest = quests["records"]
        .as_array()
        .ok_or("quests")?
        .iter()
        .map(|r| &r["definition"])
        .find(|q| q["identity"]["key"] == key)
        .ok_or("Plate Armor Quest")?;
    assert_eq!(
        quest["requirements"],
        serde_json::json!({"premium":true,"min_level":0})
    );
    assert_eq!(quest["claims"].as_array().ok_or("claims")?.len(), 1);
    let claim = quest["claims"][0]["key"].as_str().ok_or("reward claim")?;
    let rewards_json: Value = serde_json::from_str(include_str!(
        "../../../../../../content/interactions/reward_claims/reward-claims-00000-00099.json"
    ))?;
    let reward = rewards_json["records"]
        .as_array()
        .ok_or("rewards")?
        .iter()
        .map(|row| &row["definition"])
        .find(|r| r["identity"]["key"] == claim)
        .ok_or("coffin claim")?;
    let [chest] = reward["placements"]
        .as_array()
        .ok_or("placements")?
        .as_slice()
    else {
        return Err("expected one coffin".into());
    };
    assert_eq!(chest["appearance_tibia_id"], 2474);
    let binding = &chest["source_binding"];
    assert!(
        binding["legacy_unique_ids"]
            .as_array()
            .ok_or("coffin ids")?
            .iter()
            .any(|id| id["server"] == "crystalserver" && id["unique_id"] == 6173)
    );
    let pos = &binding["project_position"];
    let (x, y, floor): (u16, u16, i8) =
        serde_json::from_value(serde_json::json!([pos["x"], pos["y"], pos["z"]]))?;
    let z = -floor;
    let placements: Value = serde_json::from_str(include_str!(
        "../../../../../../content/world/npc-placements/placements-00000-00055.json"
    ))?;
    let captain = placements["records"]
        .as_array()
        .ok_or("placements")?
        .iter()
        .map(|r| &r["declaration"])
        .find(|r| r["npc"] == "oteryn:npc.captain_fearless")
        .ok_or("Fearless")?;
    let (nx, ny, nz): (u16, u16, i8) = serde_json::from_value(serde_json::json!([
        captain["cell"]["x"],
        captain["cell"]["y"],
        captain["cell"]["floor"]
    ]))?;
    let dock = TilePos {
        x: nx,
        y: ny + 1,
        floor: -nz,
    };
    let route: Value = serde_json::from_str(include_str!(
        "../../../../../../content/services/travel/ghostship.json"
    ))?;
    let arrival: (i32, i32, i16) = serde_json::from_value(route["destination"].clone())?;
    let transitions: Value = serde_json::from_str(include_str!(
        "../../../../../../content/world/transitions/teleports-00500-00885.json"
    ))?;
    let portal = transitions["records"]
        .as_array()
        .ok_or("teleports")?
        .iter()
        .map(|r| &r["declaration"])
        .find(|r| r["identity"]["key"] == "oteryn:transition.teleport.x33328_y32184_z5")
        .ok_or("Ghostship exit")?;
    let to = &portal["to"];
    let exit: Position =
        serde_json::from_value(serde_json::json!([to["x"], to["y"], to["floor"]]))?;
    assert_eq!(exit, (33290, 32480, 6));
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, NAME, true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = activated_with_loot_tables(world_id, None);
        let active = controller.active().ok_or("active content")?;
        let native = active.native_gameplay().ok_or("native gameplay")?;

        let world = super::source_world_crop::node_regions(
            TilePos { floor: z, ..dock },
            TilePos {
                x,
                y: u16::try_from(exit.1)?,
                floor: -5,
            },
            dock,
            native,
        )?;
        let base = pin.qualified_room().clone();
        let cells = world.movement_cells(base.movement_cells()).map_err(debug)?;
        let start = NativeEntryStart {
            x: dock.x.into(),
            y: dock.y.into(),
            floor: i16::from(nz),
        };
        let room = base
            .bundle_view(
                cells.clone(),
                world.frame_binding_digest(world_id),
                world.map_revision_digest(),
                start,
            )
            .ok_or("bundle room")?;
        let digest = pin.identity().server_artifact_digest();
        let mut deps = Dependencies::with_content_and_capacity(
            ChannelContentPin::from_activation(
                world_id,
                pin.activation_sequence(),
                digest,
                pin.identity().client_artifact_digest(),
                world.frame_binding_digest(world_id),
                world.map_revision_digest(),
                (start.x, start.y, start.floor),
            ),
            base,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            2,
        )?;
        deps.combat_room = Some(room);

        use crate::gameplay_transport::spell_premium_coordinator::{
            SpellPremiumCoordinator, purchase_fixture,
        };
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
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        let catalogue = NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )
        .map_err(debug)?;
        owner
            .states
            .chat
            .install_npc_talk(Arc::new(NpcTalkBook::from_model(
                &catalogue.service_model_for_project().map_err(debug)?,
            )));
        let session = deps.admitted.game_session_id;
        owner
            .states
            .chat
            .admit(session, "Fixture Hero", owner.owner_now());
        owner.states.chat.set_npc_service(session);
        let npc = {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            // Crystal world-npc.xml:705-707.
            let report = runtime
                .place_npcs(
                    &NpcPlacementTable {
                        npcs: vec![NpcPlacements {
                            key: "oteryn:npc.captain_fearless".into(),
                            placements: vec![NpcPlacement {
                                x: nx,
                                y: ny,
                                floor: dock.floor,
                                direction: MovementFacing::North,
                            }],
                        }],
                    },
                    |_| true,
                    true,
                )
                .map_err(debug)?;
            let actor = report.actors.first().ok_or("Captain Fearless")?;
            EntityRef {
                identity: actor.placement_identity(),
                generation: actor.actor_local_generation(),
            }
        };
        super::item_look_fixtures::seed_main_backpack(&h, &[("oteryn:item.tibia.i3031", 100)])
            .await?;
        assert!(owner.ensure_source_map_initialized().await);

        talk(&owner, &deps, npc, 1, "hi").await?;

        let denied = talk(&owner, &deps, npc, 2, "darashia").await?;
        assert!(super::npc_paid_travel_fixtures::line(&denied).contains("premium account"));
        assert!(!denied.inventory_changed);
        assert_eq!(travel_state(&h).await?, (100, 0, 0));
        // The refused quote and the Premium conversation use separate NPC talk windows.
        owner.clock_origin -= std::time::Duration::from_secs(1);
        owner.premium_coordinator = Some(&premium);
        owner.admit_premium(id(40), session);
        assert!(owner.session_premium_gate(session).await.premium_current());
        let quote = talk(&owner, &deps, npc, 3, "darashia").await?;
        assert_eq!(
            quote.conversation.ok_or("Darashia quote")?.lines,
            ["Do you seek a passage to Darashia for 60 gold?",]
        );
        let warning = talk(&owner, &deps, npc, 4, "yes").await?;
        assert_eq!(
            warning.conversation.ok_or("Ghostship warning")?.lines,
            ["I warn you! This route is haunted by a ghostship. Do you really want to go there?",]
        );
        assert!(!warning.inventory_changed);
        assert_eq!(position(&deps).await?, (dock.x.into(), dock.y.into(), 6));
        assert_eq!(travel_state(&h).await?, (100, 0, 0));

        let command_id = branch_command(&deps, digest)?;
        assert!(
            talk(&owner, &deps, npc, command_id, "yes")
                .await?
                .inventory_changed
        );

        assert_eq!(position(&deps).await?, arrival);
        let saved: (i32, i32, i16) =
            sqlx::query_as("SELECT tile_x,tile_y,tile_floor FROM game_character_last_positions")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(saved, position(&deps).await?);
        assert_eq!(travel_state(&h).await?, (40, 1, 0));
        let receipt: (String, i64, i64, bool) = sqlx::query_as(
            "SELECT route, fare_gold_units, base_fare_gold_units, arrived_at IS NOT NULL
             FROM game_newhaven_travel_receipts",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(
            receipt,
            (
                "oteryn:service.travel.captain_fearless/darashia".into(),
                60,
                60,
                true
            )
        );
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(digest.as_slice())
                .bind(pin.identity().client_artifact_digest().as_slice())
                .bind(world.frame_binding_digest(world_id).as_slice()).execute(&h.pool).await?;
        use StepDirection::{East, North, South, West};

        let mut admitted = deps.admitted;
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(debug)?
            .ok_or("coffin session")?;
        admitted.item_fence = Some(fence.item_fence());
        admitted.first_entry = FirstEntryOutcome::Positioned;
        // A step refreshes combat locks, which need the runtime actor's Character lease.
        super::bind_admitted_lease(&deps.runtime, deps.actor, fence.item_fence()).await?;
        owner.admit_progression_session(&mut admitted).await;
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[4, 6, 11, 15, 18],
            )
            .ok_or("movement and use capabilities")?;
        // Cross the rope bridge and approach the aft hatch over bare deck tiles.
        // Below deck, go around the bloodstains and use the coffin from the east.
        walk(
            &owner,
            &deps,
            &mut admitted,
            &[
                // Fandom Plate Armor Quest/Spoiler: descend before crossing the gangplank.
                (North, 1, (33330, 32173, 6)),
                (North, 1, (33330, 32172, 6)),
                (West, 6, (33324, 32172, 6)),
                (South, 1, (33324, 32173, 6)),
                (South, 9, (33324, 32182, 6)),
                (West, 3, (33321, 32182, 6)),
                (South, 2, (33321, 32184, 6)),
                (West, 1, (33320, 32184, 6)),
                (West, 1, (33319, 32184, 7)),
                (South, 1, (33319, 32185, 7)),
                (East, 2, (33321, 32185, 7)),
                (North, 1, (33321, 32184, 7)),
                (East, 7, (33328, 32184, 7)),
                (North, 2, (33328, 32182, 7)),
            ],
        )
        .await?;
        let coffin = (x, y, -z);
        use_object(&owner, &mut admitted, coffin, UseDisposition::Committed).await?;
        let expected = vec![("oteryn:item.tibia.i3357".to_string(), 1_i64)];
        assert_eq!(rewards(&h, claim).await?, expected);
        drop(owner);
        // Retain the actor position but discard the ingress cache before a fresh USE.
        let mut reloaded = deps.owner(&h, &authority);
        reloaded.clock_origin -= std::time::Duration::from_secs(2);
        reloaded.active_generation = Some(active);
        reloaded.movement_cells = (&cells).into();
        reloaded.premium_coordinator = Some(&premium);
        reloaded.admit_premium(id(40), session);
        admitted.continuity.next_command_id = 1;
        reloaded.admit_progression_session(&mut admitted).await;
        deps.initialize(&reloaded).await;
        assert!(reloaded.ensure_source_map_initialized().await);
        assert_eq!(
            position(&deps).await?,
            (i32::from(x) + 1, i32::from(y), -i16::from(z))
        );

        use_object(
            &reloaded,
            &mut admitted,
            coffin,
            UseDisposition::NothingToUse,
        )
        .await?;
        assert_eq!(rewards(&h, claim).await?, expected);

        // Retrace the lower deck, climb the two ladders and enter the forcefield.
        walk(
            &reloaded,
            &deps,
            &mut admitted,
            &[
                (South, 2, (33328, 32184, 7)),
                (West, 7, (33321, 32184, 7)),
                (South, 1, (33321, 32185, 7)),
                (West, 2, (33319, 32185, 7)),
            ],
        )
        .await?;
        reloaded.clock_origin -= std::time::Duration::from_secs(1);
        use_object(
            &reloaded,
            &mut admitted,
            (33319, 32184, 7),
            UseDisposition::Committed,
        )
        .await?;
        assert_eq!(position(&deps).await?, (33319, 32185, 6));
        walk(
            &reloaded,
            &deps,
            &mut admitted,
            &[
                (East, 2, (33321, 32185, 6)),
                (North, 4, (33321, 32181, 6)),
                (East, 7, (33328, 32181, 6)),
            ],
        )
        .await?;
        reloaded.clock_origin -= std::time::Duration::from_secs(1);
        use_object(
            &reloaded,
            &mut admitted,
            (33328, 32181, 6),
            UseDisposition::Committed,
        )
        .await?;
        assert_eq!(position(&deps).await?, (33328, 32182, 5));
        walk(
            &reloaded,
            &deps,
            &mut admitted,
            &[(South, 1, (33328, 32183, 5)), (South, 1, exit)],
        )
        .await?;
        assert_eq!(rewards(&h, claim).await?, expected);
        drop(reloaded);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        Ok(())
    })
}

async fn rewards(h: &Harness, claim: &str) -> TestResult<Vec<(String, i64)>> {
    Ok(sqlx::query_as(
        "SELECT i.definition_production_key,i.quantity FROM game_reward_claim_mint_receipts r
         JOIN game_item_instances i USING(item_instance_id) WHERE r.claim_production_key=$1",
    )
    .bind(claim)
    .fetch_all(&h.pool)
    .await?)
}

// Choose a confirmation command on the Ghostship branch of the test-support draw.
fn branch_command(deps: &Dependencies, digest: [u8; 32]) -> TestResult<u64> {
    use oteryn_simulation_determinism::{
        DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
    };

    let root = GameplayDecisionRoot::from_bytes(digest);
    for command in 7..4096 {
        let occurrence = crate::gameplay_transport::npc_trade_command::derived(
            b"oteryn:npc-travel:v1:0",
            deps.admitted.game_session_id,
            command,
        );
        let sample = deterministic_decision_u64(
            &root,
            DecisionOccurrenceId::from_bytes(occurrence),
            "captain-fearless-darashia",
            0,
        )?;
        if sample < u64::MAX - u64::MAX % 10 && sample.is_multiple_of(10) {
            return Ok(command);
        }
    }
    Err("no confirmation command for the requested branch".into())
}

async fn position(deps: &Dependencies) -> TestResult<(i32, i32, i16)> {
    let position = deps
        .runtime
        .lock()
        .await
        .read_actor_position(deps.actor)
        .map_err(debug)?
        .position();
    Ok((position.x, position.y, position.floor))
}

async fn travel_state(h: &Harness) -> TestResult<(i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT COALESCE(sum(i.quantity),0)::bigint FROM game_item_container_entries e
                 JOIN game_item_instances i USING(item_instance_id)
                 WHERE i.definition_production_key='oteryn:item.tibia.i3031'),
                (SELECT count(*) FROM game_newhaven_travel_receipts),
                (SELECT count(*) FROM game_character_pending_arrivals)",
    )
    .fetch_one(&h.pool)
    .await?)
}

type Position = (i32, i32, i16);

async fn walk(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    admitted: &mut AdmittedSession,
    legs: &[(StepDirection, u8, Position)],
) -> TestResult {
    for &(direction, count, destination) in legs {
        for _ in 0..count {
            let from = position(deps).await?;
            let command = admitted.continuity.next_command_id;
            let reply = wire(owner, admitted, command, 1, encode_step_intent(direction)).await?;
            assert_eq!(
                decode_step_result(&reply).map_err(debug)?,
                StepDisposition::Moved,
                "Ghostship command {command}: {direction:?} from {from:?} toward {destination:?}"
            );
        }
        assert_eq!(position(deps).await?, destination);
    }

    Ok(())
}

async fn use_object(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    (x, y, floor): (u16, u16, i8),
    expected: UseDisposition,
) -> TestResult {
    let map = owner.bundle_map().ok_or("Ghostship map")?;
    let key =
        oteryn_world_bundle::bundle::placement_key(-floor, x, y, 1).ok_or("world placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let target = WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    };
    let command = admitted.continuity.next_command_id;
    let payload =
        oteryn_protocol_oteryn::world_object::encode_use_intent(&target).map_err(debug)?;
    let result = wire(owner, admitted, command, 2, payload).await?;
    assert_eq!(
        oteryn_protocol_oteryn::world_object::decode_use_result(&result).map_err(debug)?,
        expected
    );

    Ok(())
}
