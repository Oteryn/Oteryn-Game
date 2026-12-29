//! Two players who stand on one field of a bundle world. Both have a backpack, and the first one
//! has a stack of coins in it. Nothing is unsaved, and the list is off.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, item_look_fixtures, prepare_current_session};
use crate::durability::item_mint::{
    CORPSE_MATERIALIZATION_PURPOSE_KEY, CorpseContainerPlacement, CorpseLootMintRequest,
    GroundPlacement, ItemMintCause, ItemMintOutcome, ItemMintRequest, TypedDefinitionRef,
};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::connection::{AdmittedSession, FirstEntryOutcome};
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use crate::map::boot::{BootPins, boot, native_item_definition};
use crate::map::overlay::TilePos;
use crate::world_party_runtime_postgres_cases::{
    FreshPlayerOwners, committed_fresh_player_from_source_owned,
};

const BAG: &str = "oteryn:item.tibia.i2854";
pub(super) const COIN: &str = "oteryn:item.tibia.i3031";
pub(super) const STACK: u8 = 7;
const CORPSE: &str = "oteryn:item.tibia.i5973";
const START: MovementLocalPosition = MovementLocalPosition {
    x: 6,
    y: 0,
    floor: 7,
};
/// Beside both players.
const FIELD: MovementLocalPosition = MovementLocalPosition {
    x: 7,
    y: 0,
    floor: 7,
};

/// Run `exercise` in this world. Without the PostgreSQL route there is nothing to run.
/// The scenario whose ground carries tile facts.
pub(super) const ATTACK_FIELD: &str = "monster_beside_lane";

/// The scenario with one more free tile, east of the two fields.
pub(super) const STEP_FIELD: &str = "step_beside_writes";

pub(super) fn run_two_players(
    name: &'static str,
    exercise: impl for<'a, 'f, 's> AsyncFnOnce(
        &ComposedFreshAdmission<'a, 'f, 's>,
        &Harness,
        [AdmittedSession; 2],
    ) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    run_two_players_with_reads(name, 0, exercise)
}

/// [`run_two_players`] on a root with `reads` read connections beside the write connection.
pub(super) fn run_two_players_with_reads(
    name: &'static str,
    reads: u32,
    exercise: impl for<'a, 'f, 's> AsyncFnOnce(
        &ComposedFreshAdmission<'a, 'f, 's>,
        &Harness,
        [AdmittedSession; 2],
    ) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        name,
        super::kill_reward_e2e_fixtures::scenario_thread::LARGE_STACK_BYTES,
        move || scenario(name, reads, exercise),
    )
}

fn scenario(
    name: &'static str,
    reads: u32,
    exercise: impl for<'a, 'f, 's> AsyncFnOnce(
        &ComposedFreshAdmission<'a, 'f, 's>,
        &Harness,
        [AdmittedSession; 2],
    ) -> TestResult,
) -> TestResult {
    run(async move |admin| {
        let mut harness = Harness::create_with_admission_seed(admin, name, true, false).await?;
        if reads > 0 {
            harness.root = harness.root.clone().with_test_read_connections(reads);
        }
        super::reset();
        prepare_current_session(&harness).await?;
        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                .fetch_one(&harness.pool)
                .await?;
        let (peer, _) = committed_fresh_player_from_source_owned(
            &FreshPlayerOwners {
                root: harness.root.clone(),
                node: harness.node.clone(),
                recovery: &harness.recovery,
            },
            60,
            63,
            70,
            now,
            None,
        )
        .await
        .map_err(|error| format!("the second player: {error}"))?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        deps.room = pin.qualified_room().clone();
        let generation = controller.active().ok_or("active generation")?;
        let native = generation.native_gameplay().ok_or("native gameplay")?;
        let index = native.item_index().ok_or("item index")?;
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (bytes, mut pins) = crate::map::boot::tests::bundle_with_item_ids(
            (BAG, reference(BAG).ok_or("bag ref")?.get() - 1),
            (COIN, reference(COIN).ok_or("coin ref")?.get() - 1),
        );
        let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
        if name == ATTACK_FIELD {
            // Only a ground of the source map has the tile facts an attack asks for.
            let grass = bundle.manifest.palette.first_mut().ok_or("ground")?;
            grass.key = "oteryn:terrain.tibia.i409".into();
        }
        let sector = bundle.sectors.first_mut().ok_or("sector")?;
        let tile = sector
            .tiles
            .iter_mut()
            .find(|tile| tile.x == 7)
            .ok_or("field")?;
        tile.items.truncate(1);
        let field = tile.items.clone();
        if name == ATTACK_FIELD {
            // The attacker stands beside the field, and its own tile needs the facts as well.
            for beside in sector.tiles.iter_mut().filter(|tile| tile.x == 6) {
                beside.items.clone_from(&field);
            }
        }
        if name == STEP_FIELD {
            let mut free = tile.clone();
            free.x += 1;
            sector.tiles.push(free);
        }
        let bytes =
            oteryn_world_bundle::writer::write(&bundle.manifest, &bundle.sectors, &bundle.spawns)
                .map_err(debug)?;
        pins.digest = oteryn_world_bundle::bundle::read(&bytes)
            .map_err(debug)?
            .digest;
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let world = boot(
            &bytes,
            &BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: TilePos {
                    x: 6,
                    y: 0,
                    floor: -7,
                },
            },
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |key| native_item_definition(Some(native), key),
        )
        .map_err(debug)?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let combat_room = deps
            .room
            .bundle_view(
                cells.clone(),
                pin.frame_binding().digest(),
                world.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: 6,
                    y: 0,
                    floor: 7,
                },
            )
            .ok_or("browse combat room")?;
        let content_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            world.map_revision_digest(),
            (6, 0, 7),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            // Creatures leave room for players to enter.
            16,
            content_pin,
        )
        .map_err(debug)?;
        let mut enter = |session| {
            let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
            let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .initialize_pinned_test_position(actor, START)
                .map_err(debug)?;
            Ok::<_, Box<dyn std::error::Error>>(actor)
        };
        deps.actor = enter(deps.admitted.game_session_id)?;
        let second = enter(peer.current_game_session_id())?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&combat_room));
        deps.initialize(&owner).await;
        deps.initialize_player(&owner, second, peer.current_game_session_id())
            .await;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        let mut players = [deps.admitted; 2];
        for (player, (actor, current)) in players
            .iter_mut()
            .zip([(deps.actor, current), (second, peer)])
        {
            let session = current.current_game_session_id();
            deps.runtime
                .lock()
                .await
                .bind_attacker_lease(actor, session, current.current_character_lease())
                .map_err(debug)?;
            let fence = item_fence_of(current).ok_or("item fence")?;
            sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
                .bind(fence.character_id.as_bytes().as_slice()).execute(&harness.pool).await?;
            player.game_session_id = session;
            player.runtime_actor = Some(actor);
            player.first_entry = FirstEntryOutcome::Positioned;
            player.item_fence = Some(fence);
        }
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
        item_look_fixtures::seed_main_backpack(&harness, &[(COIN, i64::from(STACK))]).await?;
        let second = *peer.commit().character_id().as_bytes();
        item_look_fixtures::seed_character_backpack_id(&harness.pool, second, 90, &[]).await?;
        // What may be carried follows from the level, so both have the row that the first
        // experience makes.
        let mut tx = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO game_character_progression_state \
             SELECT character_id,character_revision,1,0,'profile-1','ruleset-1','content-1', \
                    'simulation-1','evidence-1','declaration-1','policy-1','reward-1' \
               FROM game_character_roots WHERE lifecycle=1 ON CONFLICT(character_id) DO NOTHING",
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        let result = exercise(&owner, &harness, players).await;
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        result
    })
}

/// A corpse on the field with `loot` in it. The first player did the most damage, and by now
/// everybody may loot it. The answer is the corpse and its entry.
pub(super) async fn lay_corpse(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    first: AdmittedSession,
    loot: &str,
) -> TestResult<([u8; 16], [u8; 16])> {
    let fence = first.item_fence.ok_or("item fence")?;
    let typed = |family: &str, key: &str| TypedDefinitionRef {
        family: family.into(),
        production_key: key.into(),
        revision_ref: "definition-r1".into(),
    };
    let cause = |purpose: &str, ordinal| {
        ItemMintCause::for_test(
            first.world_id,
            first.channel_id,
            fence.scope_ownership_generation,
            99,
            1,
            typed("LootTable", "fixture:loot.two_players"),
            purpose.into(),
            ordinal,
        )
    };
    let cell = crate::durability::map_item_mint_audit::map_item_spatial_position(
        u16::try_from(FIELD.x)?,
        u16::try_from(FIELD.y)?,
        i8::try_from(FIELD.floor)?,
    );
    let mut corpse = harness
        .root
        .freeze_item_mint(
            owner.character,
            &harness.node,
            ItemMintRequest {
                cause: cause(CORPSE_MATERIALIZATION_PURPOSE_KEY, 0),
                item: typed("Item", CORPSE),
                quantity: 1,
                ground: GroundPlacement {
                    spatial_position: cell.clone(),
                    corpse_ref: id(99).to_vec(),
                    map_revision: "map-1".into(),
                    content_revision: "content-1".into(),
                    native_room_placement_context: id(6).to_vec(),
                },
                content_revision: "content-1".into(),
                ruleset_revision: "ruleset-1".into(),
                sim_revision: "sim-1".into(),
            },
        )
        .await
        .map_err(debug)?;
    let permit = owner.optional_spell_lane_permit().await.ok_or("permit")?;
    let killer = *fence.character_id.as_bytes();
    let ItemMintOutcome::Committed(lies) = harness
        .root
        .commit_corpse_mint(&permit, owner.character, &harness.node, &mut corpse, killer)
        .await
        .map_err(debug)?
    else {
        return Err("a new corpse".into());
    };
    let corpse = lies.item_instance_id;
    let mut entry = harness
        .root
        .freeze_corpse_loot_mint(
            owner.character,
            &harness.node,
            CorpseLootMintRequest {
                cause: cause("fixture:purpose.two_players", 1),
                item: typed("Item", loot),
                quantity: 1,
                placement: CorpseContainerPlacement {
                    corpse_item_instance_id: corpse,
                    placement_ordinal: 1,
                    fluid_subtype: None,
                },
                content_revision: "content-1".into(),
                ruleset_revision: "ruleset-1".into(),
                sim_revision: "sim-1".into(),
            },
        )
        .await
        .map_err(debug)?;
    let ItemMintOutcome::Committed(inside) = harness
        .root
        .commit_corpse_loot_mint(&permit, owner.character, &harness.node, &mut entry)
        .await
        .map_err(debug)?
    else {
        return Err("its loot".into());
    };
    drop(permit);
    let cell = cell.try_into().map_err(|_| "corpse cell")?;
    super::placed_corpse_fixtures::fixture_corpse(&harness.pool, corpse, cell, killer, 11_000)
        .await?;
    let mut runtime = owner.runtime.lock().await;
    let creature = runtime.admit_pinned_test_creature(FIELD).map_err(debug)?;
    runtime
        .commit_monster_lab_damage(creature, b"two-players", 20)
        .map_err(debug)?;
    let mut death = runtime.borrow_combat_death();
    let receipt = death.committed_lethal_receipt(creature).map_err(debug)?;
    death.project_committed_lethal(receipt).map_err(debug)?;
    runtime
        .bind_corpse_item(creature, corpse, "Item", CORPSE, "definition-r1")
        .map_err(debug)?;
    Ok((corpse, inside.item_instance_id))
}
