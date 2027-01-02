use super::TestResult;
use super::world_contribution_fixtures::{junkar_route, quote_junkar_route, save};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[test]
fn three_pumps_share_one_drain_cycle() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "awash-three-pumps",
        256 << 20,
        awash_pump,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED awash-three-pumps duration={:?} success={}",
        start.elapsed(),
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

fn approach(p: Position) -> Position {
    Position { y: p.y - 1, ..p }
}

fn awash_pump() -> TestResult {
    use super::fixture::{Harness, debug, id, run};
    use crate::foundation::{ChannelContentPin, CharacterId, CharacterLease};
    use crate::gameplay_transport::connection::FirstEntryOutcome;
    use oteryn_gameplay_quests::quest::{
        loader::load_embedded_quest_state, world_callbacks::Offering,
    };
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
    };
    use std::sync::Arc;

    // Fandom Awash World Change/Spoiler. One extra nugget tests refusal at capacity.
    const GOAL: u16 = 202;
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = Arc::new(loaded.catalogue().clone());
    let callbacks: Vec<_> = catalogue
        .authored_bindings()
        .ok_or("production quest bindings")?
        .world_callbacks()
        .filter(|callback| callback.quest == "oteryn:quest.awash_world_change")
        .collect();
    assert_eq!(callbacks.len(), 3);

    let coal = callbacks[0]
        .item_on_target
        .as_ref()
        .ok_or("pump fuel")?
        .item
        .clone();
    let coal_id = coal
        .strip_prefix("oteryn:item.tibia.i")
        .ok_or("coal id")?
        .parse::<u16>()?;
    let mut pumps = callbacks
        .into_iter()
        .map(|callback| callback.selector.native.clone().ok_or("native pump"))
        .collect::<Result<Vec<_>, _>>()?;
    pumps.sort_by_key(|p| p.position.y);
    let player = approach(pumps[0].position);
    let floor = -i16::from(player.floor);
    run(async move |admin| {
        super::reset();
        let h = Harness::create_with_admission_seed(admin, "awash_pump", false, false).await?;
        super::prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, activation) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let generation = controller.active().ok_or("generation")?;
        let native = generation.native_gameplay().ok_or("native")?;

        let patches = pumps
            .iter()
            .map(|pump| {
                let p = pump.position;
                (p.x - 1, p.y - 1, p.x + 1, p.y + 1, p.floor)
            })
            .collect::<Vec<_>>();
        let bundle = super::questpc8_native_slice::world_with_production_items(
            native,
            &patches,
            &[],
            tile(player),
        )?;
        let base = activation.qualified_room().clone();
        let cells = bundle
            .movement_cells(base.movement_cells())
            .map_err(debug)?;
        let pin = ChannelContentPin::from_activation(
            world,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            bundle.frame_binding_digest(world),
            bundle.map_revision_digest(),
            (i32::from(player.x), i32::from(player.y), floor),
        );
        let mut deps = super::Dependencies::with_content_and_capacity(
            pin,
            base,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            4,
        )?;
        deps.combat_room = Some(
            activation
                .qualified_room()
                .bundle_view(
                    cells,
                    bundle.frame_binding_digest(world),
                    bundle.map_revision_digest(),
                    crate::content::NativeEntryStart {
                        x: player.x.into(),
                        y: player.y.into(),
                        floor,
                    },
                )
                .ok_or("pump room")?,
        );
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(generation);
        owner.movement_cells = deps
            .combat_room
            .as_ref()
            .ok_or("pump room")?
            .movement_cells()
            .into();
        owner.quest_catalogue = Some(catalogue);
        owner.reset_epoch = 1;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "pump fence")?
            .ok_or("pump fence")?;
        admitted.item_fence = Some(fence.item_fence());
        {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .initialize_pinned_test_position(
                    deps.actor,
                    super::quest_world_callbacks_fixtures::local(player),
                )
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    deps.actor,
                    admitted.game_session_id,
                    CharacterLease::new(
                        CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                        fence.character_lease_generation,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
        }
        prepare_pump_inventory(&h, &owner, &admitted, bundle.frame_binding_digest(world)).await?;
        deps.initialize(&owner).await;
        owner.admit_progression_session(&mut admitted).await;
        owner.admit_quest_session(&admitted).await;
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[4, 6, 11, 15, 18],
            )
            .ok_or("item use capabilities")?;

        save(&h, world, 1).await?;
        // Prepare the independent Steamship prerequisite through its World owner.
        fund_steamship(&h, &authority, world).await?;
        let route = junkar_route("robsons_isle")?;
        use crate::durability::npc_travel::TravelRefusal;
        assert_eq!(
            quote_junkar_route(&owner, &h, admitted.game_session_id, &route).await?,
            Err(TravelRefusal::UnavailableRoute)
        );
        let selected = native
            .item_index()
            .and_then(|index| index.definition_ref("Item", &coal, "definition-r1"))
            .ok_or("native coal")?;

        let mut used = 0;
        let mut refused = false;
        // Deliver one stack at each of the first two pumps, then finish at the third.
        for (batch, count) in [20; 10].into_iter().chain([GOAL - 200 + 1]).enumerate() {
            let pump = &pumps[batch.min(pumps.len() - 1)];
            // The middle pump has a wall to its north. Approach it from the east.
            let player = if batch == 1 {
                Position {
                    x: pump.position.x + 1,
                    ..pump.position
                }
            } else {
                approach(pump.position)
            };
            super::l6_native_signs_fixtures::relocate(
                &owner,
                deps.actor,
                admitted.game_session_id,
                player,
            )
            .await?;
            // Only seed the fuel. Every tally increment comes from a player USE.
            super::quest_world_callbacks_fixtures::input_item(
                &owner,
                fence.item_fence(),
                &Offering {
                    position: player,
                    item: coal.clone(),
                    count,
                },
                8701 + u64::try_from(batch)?,
                true,
            )
            .await?;
            for _ in 1..=count {
                // Each committed use advances the pump's placement revision.
                let target = super::questpc8_authored_programmes_fixtures::object_target(
                    &owner,
                    tile(pump.position),
                    pump.ordinal,
                )?;
                let payload = encode_item_use_intent(&UseIntent {
                    target: UseTarget::Item(std::num::NonZeroU64::new(1).ok_or("tool handle")?),
                    use_with_map_item: Some(MapUseTarget::Object(target)),
                    use_with: None,
                    use_with_position: None,
                })
                .map_err(debug)?;
                owner.clock_origin = owner
                    .clock_origin
                    .checked_sub(std::time::Duration::from_secs(1))
                    .ok_or("advance pump use clock")?;
                let command = admitted.continuity.next_command_id;
                let (end, disposition, wire) = super::item_craft_fixtures::exchange(
                    &owner,
                    admitted,
                    command,
                    &payload,
                    Some(selected),
                )
                .await?;
                admitted = end;

                if used == GOAL {
                    assert_eq!(disposition, UseDisposition::Rejected);
                    refused = true;
                    continue;
                }
                assert_eq!(
                    disposition,
                    UseDisposition::Committed,
                    "pump {:?}, coal {}",
                    pump.position,
                    used + 1
                );
                used += 1;
                if used == GOAL - 1 {
                    assert!(!h.root.world_change_active(world, "awash_pumping").await?);
                }
                if used == GOAL {
                    // A wire retry returns the receipt. A fresh command above must fail.
                    let (end, replay, _) = super::item_craft_fixtures::exchange(
                        &owner, admitted, command, &wire, None,
                    )
                    .await?;
                    admitted = end;
                    assert_eq!(replay, UseDisposition::Committed);
                }
            }
            let tally:i64 = sqlx::query_scalar("SELECT tally::bigint FROM game_world_change_tallies WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=1 AND resource='awash_coal'")
                .bind(world.as_bytes().as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(tally, i64::from(used));
            assert_eq!(
                super::qengine_voucher_stories_fixtures::quantity(&h, coal_id).await?,
                i64::from(used == GOAL)
            );
        }
        assert_eq!(used, GOAL);
        assert!(refused);
        assert!(h.root.world_change_active(world, "awash_pumping").await?);
        assert!(!h.root.world_change_active(world, "awash").await?);
        assert!(!h.root.world_change_active(world, "steamship").await?);

        assert_eq!(
            quote_junkar_route(&owner, &h, admitted.game_session_id, &route).await?,
            Err(TravelRefusal::UnavailableRoute)
        );
        save(&h, world, 2).await?;
        assert!(h.root.world_change_active(world, "awash").await?);
        assert_eq!(
            quote_junkar_route(&owner, &h, admitted.game_session_id, &route).await?,
            Ok(route.route.price)
        );
        assert!(!h.root.world_change_active(world, "awash_pumping").await?);
        // Pay the advertised fare from carried gold, then retry the same receipt.
        let session = admitted.game_session_id;
        let mut request = super::npcfix_m38_travel_return_fixtures::request(
            &owner,
            &deps,
            admitted.continuity.next_command_id,
            "junkar_thais",
        )
        .await?;
        let destination = &route.route.destination;
        request.route = route.clone();
        request.arrival.destination =
            crate::durability::character_last_position::LastPositionCell {
                x: destination.x,
                y: destination.y,
                floor: destination.floor,
            };
        request.fee.fee_gold_units = route.route.price;
        super::quest_world_callbacks_fixtures::input_item(
            &owner,
            fence.item_fence(),
            &Offering {
                position: approach(pumps[2].position),
                item: request.fee.change.gold.production_key.clone(),
                count: u16::try_from(route.route.price)?,
            },
            8800,
            true,
        )
        .await?;
        super::npcfix_m38_travel_return_fixtures::commit(&owner, session, request.clone()).await?;
        super::npcfix_m38_travel_return_fixtures::commit(&owner, session, request).await?;
        assert_eq!(
            quote_junkar_route(&owner, &h, session, &route).await?,
            Err(TravelRefusal::ArrivalPending)
        );
        let received: (i64, i32, i32, i16) = sqlx::query_as(
            "SELECT r.fare_gold_units, a.tile_x, a.tile_y, a.tile_floor
             FROM game_newhaven_travel_receipts r JOIN game_character_pending_arrivals a
             USING (character_id, occurrence_id) WHERE r.character_id=encode($1,'hex')::uuid",
        )
        .bind(fence.character_id.as_bytes().as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(
            received,
            (
                i64::try_from(route.route.price)?,
                destination.x,
                destination.y,
                destination.floor
            )
        );
        let receipts: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_newhaven_travel_receipts")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(receipts, 1);
        save(&h, world, 3).await?;
        assert!(!h.root.world_change_active(world, "awash").await?);
        assert!(h.root.world_change_active(world, "steamship").await?);
        assert_eq!(
            quote_junkar_route(&owner, &h, admitted.game_session_id, &route).await?,
            Err(TravelRefusal::UnavailableRoute)
        );

        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn fund_steamship(
    h: &super::fixture::Harness,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
    world: crate::foundation::WorldId,
) -> TestResult {
    use super::fixture::debug;
    use crate::durability::world_event::changes::{self, ContributionWrite};
    use oteryn_gameplay_world_change::owner::ContributionKind;

    let recovery = authority.record_for(&h.root).map_err(debug)?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    assert_eq!(
        changes::contribute(
            &mut tx,
            &recovery,
            world,
            1,
            [4; 16],
            ContributionKind::Coal,
            200
        )
        .await?,
        ContributionWrite::Applied(200)
    );
    tx.commit().await?;
    Ok(())
}

async fn prepare_pump_inventory(
    h: &super::fixture::Harness,
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &super::AdmittedSession,
    frame: [u8; 32],
) -> TestResult {
    use super::fixture::{debug, id};
    let generation = owner.active_generation.ok_or("generation")?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice()).bind(frame.as_slice())
        .execute(&h.pool).await?;
    let fence = admitted.item_fence.ok_or("pump item fence")?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            owner.character,
            &h.node,
            &fence,
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    let native = generation.native_gameplay().ok_or("native")?;
    h.root
        .grant_starter_items(
            owner.character,
            &h.node,
            &fence,
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            &crate::durability::starter_grant::StarterTemplate::main(),
        )
        .await
        .map_err(debug)?;
    Ok(())
}
