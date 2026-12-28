//! One character, from the pressure plates through the reward vault.
//! The chamber entrance lacks a map destination, so this is a slice.
use super::{
    Dependencies, TestResult, demon_helmet_access_fixtures as access,
    fixture::{Harness, debug, id},
    full_world_support::position,
    kill_reward_e2e_fixtures::scenario_thread,
    qengine_kill_stories_fixtures::move_actor,
    quest_world_callbacks_fixtures::{callback, local},
    questpc8_authored_programmes_fixtures::{object_target, step, use_target},
};
use crate::durability::{item_mint::TypedDefinitionRef, starter_grant::StarterTemplate};
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
    item_ref_admission::NativeItemWeights,
    last_position::AdmissionPosition,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use crate::map::{
    overlay::TilePos,
    view::{MapFacts, placement_key},
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{loader::load_embedded_quest_state, world_callbacks::Position};
use oteryn_protocol_oteryn::{
    world_object::UseDisposition,
    world_spatial::StepDirection::{East, North, West},
};
use std::sync::Arc;

#[test]
fn demon_helmet_access_and_three_rewards() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result = scenario_thread::run_async_with_stack(256 << 20, async |admin| {
        let h = Harness::create_with_admission_seed(admin, "demon_helmet_journey", false, false)
            .await?;
        scenario_thread::with_fixture(h, play).await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED demon_helmet_access_and_three_rewards duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

fn tile(p: Position) -> TilePos {
    TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

async fn rewards(h: &Harness, character: &[u8; 16]) -> TestResult<Vec<(String, String, i64)>> {
    Ok(sqlx::query_as("SELECT c.claim_production_key,i.definition_production_key,i.quantity::bigint
        FROM game_reward_claims c
        JOIN game_reward_claim_mint_receipts r ON r.transaction_id=c.claimed_transaction_id
        JOIN game_item_container_entries e ON e.item_instance_id=r.item_instance_id AND e.character_id=c.character_id
        JOIN game_item_instances i ON i.item_instance_id=r.item_instance_id
        WHERE c.character_id=encode($1,'hex')::uuid ORDER BY 1")
        .bind(character.as_slice()).fetch_all(&h.pool).await?)
}

async fn play(h: &Harness) -> TestResult {
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;

    let pads = callback(access::PADS)?;
    let lever = callback(access::LEVER)?;
    assert_eq!(pads.quest, lever.quest);
    let definitions: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00000-00099.json"
    )))?;
    let quest = definitions["records"]
        .as_array()
        .ok_or("quests")?
        .iter()
        .map(|r| &r["definition"])
        .find(|q| q["identity"]["key"] == lever.quest)
        .ok_or("Demon Helmet Quest")?;
    let level = u32::try_from(quest["requirements"]["min_level"].as_u64().ok_or("level")?)?;
    assert_eq!(quest["requirements"]["premium"], true);
    let claims = quest["claims"].as_array().ok_or("claims")?;
    let mut chests = super::quest_catalogue_chests_fixtures::cases()?
        .into_iter()
        .filter(|c| c.servable && claims.iter().any(|r| r["key"] == c.claim))
        .collect::<Vec<_>>();
    chests.sort_by_key(|c| c.unique);
    // Crystal 201189f8 chest.lua:799-818, north to south.
    assert_eq!(
        chests
            .iter()
            .map(|c| (c.unique, c.root.as_str(), c.quantity))
            .collect::<Vec<_>>(),
        [
            (6029, "oteryn:item.tibia.i3554", 1),
            (6030, "oteryn:item.tibia.i3387", 1),
            (6031, "oteryn:item.tibia.i3420", 1)
        ]
    );
    let start = access::start(access::PADS)?;
    let walls = pads.effects.scene.as_ref().ok_or("walls")?;
    let source = lever.selector.native.ok_or("lever")?;
    let scene = lever.effects.scene.as_ref().ok_or("lever scene")?;
    let (portal, landing) = scene
        .open
        .iter()
        .find_map(|e| Some((e.position, e.destination?)))
        .ok_or("exit")?;
    let stone = scene
        .open
        .iter()
        .find(|e| e.remove.is_some())
        .ok_or("stone")?
        .position;
    let mut positions = vec![source.position, portal, landing, stone];
    positions.extend(walls.open.iter().map(|e| e.position));
    positions.extend(&walls.player_pads);
    let world = super::qc_pinned_world::crop(native, start, &positions)?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = super::rust_lottery_fixtures::bundle_action_room(
        activated.qualified_room(),
        &world,
        world_id,
        &cells,
    )?;
    let origin = local(start);
    let frame = room.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        room.map_revision_digest(),
        (origin.x, origin.y, origin.floor),
    );
    let mut deps = Dependencies::with_content_and_capacity(
        pin,
        room.clone(),
        native.spell_book().clone(),
        64,
    )?;
    deps.combat_room = Some(room);
    {
        let mut runtime = deps.runtime.lock().await;
        runtime.use_classic_creature_deaths().map_err(debug)?;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
    }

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
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    owner.premium_coordinator = Some(&premium);

    let mut a = deps.admitted;
    a.first_entry = FirstEntryOutcome::Positioned;
    a.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[3, 4, 6, 11, 13, 15, 16])
            .ok_or("Demon Helmet journey capabilities")?;
    let first = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fresh fence")?;
    a.item_fence = Some(first.item_fence());
    deps.bind_lease(first.item_fence()).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &first.item_fence(),
            generation.identity().server_artifact_digest(),
            request.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &first.item_fence(),
            &NativeItemWeights(native),
            &StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut a).await;
    super::qengine_outfit_stories_fixtures::earn_level(&owner, &a, &authority, level).await?;
    owner.admit_premium(id(40), a.game_session_id);
    owner.admit_quest_session(&a).await;
    deps.initialize(&owner).await;
    assert!(owner.track_restored(
        a.game_session_id,
        deps.actor,
        &AdmissionPosition::FirstLogin,
        first
    ));
    // One player fails, the second opens all walls, stepping off restores them.
    access::exercise(&mut owner, &mut a, access::PADS).await?;
    // The second helper remains on the east plate. Reopen, hand the west
    // plate to a teammate, then cross the actual middle wall from the south.
    step(&mut owner, &mut a, 5, North).await?;
    assert!(
        crate::gameplay_transport::within_operation(
            tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW,
            owner.settle_step_publications(deps.actor, a.game_session_id)
        )
        .await?
    );
    let gate = walls.open.get(1).ok_or("middle wall")?.position;
    let middle = placement_key(tile(gate), 1).ok_or("wall key")?;
    assert!(owner.bundle_map().ok_or("map")?.facts.base_hidden(middle));
    move_actor(
        &owner,
        deps.actor,
        local(Position {
            y: gate.y + 1,
            ..gate
        }),
    )
    .await?;
    {
        let mut runtime = owner.runtime.lock().await;
        let session = crate::foundation::GameSessionId::decode(&id(52)).map_err(debug)?;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let helper = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(helper, local(walls.player_pads[0]))
            .map_err(debug)?;
    }
    step(&mut owner, &mut a, 6, North).await?;
    assert_eq!(position(&owner, deps.actor).await?, local(gate));
    step(&mut owner, &mut a, 7, North).await?;
    assert_eq!(
        position(&owner, deps.actor).await?,
        local(Position {
            y: gate.y - 1,
            ..gate
        })
    );

    // Find the sole portal west of the return landing on this cave sector.
    let appearance = scene
        .open
        .iter()
        .find(|e| e.position == portal)
        .and_then(|e| e.create)
        .ok_or("portal appearance")?;
    let base = owner.bundle_map().ok_or("map")?.overlay.base();
    let entrance = (landing.x / 32 * 32..landing.x)
        .rev()
        .find(|&x| {
            base.tile(x, landing.y, landing.floor)
                .is_some_and(|tile| tile.appearance(1) == Some(appearance))
        })
        .ok_or("cave portal")?;
    move_actor(
        &owner,
        deps.actor,
        local(Position {
            x: entrance + 1,
            ..landing
        }),
    )
    .await?;
    step(&mut owner, &mut a, 8, West).await?;
    eprintln!(
        "Chamber portal x={entrance}, after STEP {:?}",
        position(&owner, deps.actor).await?
    );

    // The map has no transition into the chamber. Resume beside its east lever.
    move_actor(&owner, deps.actor, local(access::start(access::LEVER)?)).await?;
    let stone_key = placement_key(tile(stone), 1).ok_or("stone key")?;
    let target = object_target(&owner, tile(source.position), source.ordinal)?;
    assert!(
        !owner
            .bundle_map()
            .ok_or("map")?
            .facts
            .base_hidden(stone_key)
    );
    assert_eq!(
        use_target(&mut owner, &mut a, 9, &target).await?,
        UseDisposition::Committed
    );
    let map = owner.bundle_map().ok_or("map")?;
    assert!(map.facts.base_hidden(stone_key));
    assert_eq!(
        map.facts.quest_portal_destination(tile(portal), 0),
        Some(tile(landing))
    );
    let mut command = 10;
    for _ in stone.x..access::start(access::LEVER)?.x {
        step(&mut owner, &mut a, command, West).await?;
        command += 1;
    }
    assert_eq!(position(&owner, deps.actor).await?, local(stone));
    let character = first.character_id.as_bytes();
    let mut expected = Vec::new();
    assert_eq!(rewards(h, character).await?, expected);
    for chest in &chests {
        let (x, y, floor) = chest.position;
        let at = TilePos { x, y, floor };
        let map = owner.bundle_map().ok_or("map")?;
        let ordinal = super::qc_pinned_world::ordinal(
            map.overlay.base().tile(x, y, floor).ok_or("chest tile")?,
            chest.appearance,
            Some(chest.unique),
        )?;
        let target = object_target(&owner, at, ordinal)?;
        assert_eq!(
            use_target(&mut owner, &mut a, command, &target).await?,
            UseDisposition::Committed,
            "{}",
            chest.claim
        );
        command += 1;
        expected.push((
            chest.claim.clone(),
            chest.root.clone(),
            i64::from(chest.quantity),
        ));
        expected.sort();
        assert_eq!(rewards(h, character).await?, expected);
        let replay = object_target(&owner, at, ordinal)?;
        assert_eq!(
            use_target(&mut owner, &mut a, command, &replay).await?,
            UseDisposition::NothingToUse
        );
        command += 1;
        assert_eq!(rewards(h, character).await?, expected);
    }
    let addon_track = oteryn_gameplay_quests::quest::reward_callbacks::load()?
        .into_iter()
        .find(|r| r.quest == lever.quest && r.key.ends_with("/l3-demon-shield"))
        .and_then(|r| r.storage.into_iter().next())
        .ok_or("shield addon requirement")?
        .track;
    eprintln!(
        "After three claims, Avar Tar track {addon_track}={}",
        super::engworldchg_journals_fixtures::value(h, &addon_track).await?
    );
    for _ in stone.x..portal.x {
        step(&mut owner, &mut a, command, East).await?;
        command += 1;
    }
    step(&mut owner, &mut a, command, North).await?;
    assert_eq!(position(&owner, deps.actor).await?, local(landing));
    Ok(())
}
