//! Pick the Hero Cave passage, trigger the seal and claim the Premium coffin once.
use super::{
    TestResult,
    classic_quest_native_fixtures::{p, use_tool, walk_to},
    explorer_brooch_journey_fixtures::{self as journey, Route, cell},
    fixture::debug,
};
use crate::gameplay_transport::{
    connection::{FreshAdmissionAuthority, UseCommand},
    item_move::{LoopMove, LoopMoveResult, LoopTarget},
    item_view::ItemKey,
};
use oteryn_gameplay_quests::quest::world_callbacks::Offering;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};

#[derive(serde::Deserialize)]
struct Room {
    demon: &'static str,
    spawns: Vec<(u16, u16)>,
    x: u16,
    y: u16,
    z: i8,
}

#[test]
fn parchment_room_pick_passage_trap_and_coffin() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let room: Room = serde_json::from_str(include_str!(
        "../../../../../../content/quests/parchment-room.json"
    ))?;
    let quest = "oteryn:quest.parchment_room_quest";
    let claim = "oteryn:reward-claim.quest.u7_2.parchment_room.bag";
    // The B3 rope spot i386 on floor 14 is directly under this dirt tile.
    let dirt = p(33094, 31626, 13);
    let start = cell(dirt.x + 1, dirt.y, 13);
    // spawns-52000-53999.json, centre one tile south of the coffin.
    let spawn = cell(room.x - 1, room.y + 1, room.z);
    let route = Route {
        quest,
        start,
        spawn: Some((room.demon, spawn)),
    };
    journey::run(
        "parchment-room",
        route,
        async move |owner, h, mut player, _| {
            let fence = player.item_fence.ok_or("item fence")?;
            for (ordinal, key) in ["oteryn:item.tibia.i3456", "oteryn:item.tibia.i3003"]
                .into_iter()
                .enumerate()
            {
                super::quest_world_callbacks_fixtures::input_item(
                    owner,
                    fence,
                    &Offering {
                        position: dirt,
                        item: key.into(),
                        count: 1,
                    },
                    900 + u64::try_from(ordinal)?,
                    true,
                )
                .await?;
            }
            journey::claims(h, &player, &[], 0).await?;
            assert_eq!(
                use_tool(owner, &mut player, 3456, dirt, 0, 0).await?,
                UseDisposition::Committed
            );
            journey::assert_at(owner, &player, start).await?;
            // Crystal data-global/startup/tables/tile_pick.lua:11 binds action 101 here.
            journey::step_expect(
                owner,
                &mut player,
                StepDirection::West,
                StepDisposition::Moved,
            )
            .await?;
            journey::assert_at(owner, &player, cell(dirt.x, dirt.y, 14)).await?;
            journey::walk_to(owner, &mut player, cell(33071, 31620, 14)).await?;
            journey::step_expect(
                owner,
                &mut player,
                StepDirection::West,
                StepDisposition::Moved,
            )
            .await?;
            journey::assert_at(owner, &player, cell(33070, 31620, 15)).await?;
            let coffin = p(room.x, room.y, room.z);
            let premium = super::qengine_endgame_stories_fixtures::current_premium(h).await?;
            // Borrow the local Premium fixture while retaining the same session and map.
            let mut room_owner = super::ComposedFreshAdmission {
                activity_runtimes: Default::default(),
                ..owner.clone()
            };
            let owner = &mut room_owner;
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(super::fixture::id(40), player.game_session_id);
            let target = journey::chest(owner, claim)?;
            super::annihilator_route_fixtures::refuse_distant_use(owner, &player, &target).await?;
            journey::claims(h, &player, &[], 0).await?;
            let placement = oteryn_gameplay_items::map_pickup::PARCHMENT_SEAL_PLACEMENT;
            let request = LoopMove {
                item: ItemKey::MapBase {
                    bundle_digest: owner.bundle_map().ok_or("map")?.overlay.base().digest(),
                    placement_key: placement,
                    reset_epoch: owner.reset_epoch,
                },
                target: LoopTarget::MainBackpack,
                count: None,
                slot: None,
            };
            let session = player.game_session_id;
            let command = |command_id| UseCommand {
                game_session_id: session,
                command_id,
                item_fence: Some(fence),
            };
            // This move skips the wire, so it must not use up a number of the wire commands.
            const DIRECT_MOVE: u64 = 1_000_000;
            let actor = player.runtime_actor.ok_or("actor")?;
            walk_to(owner, &mut player, coffin, 1).await?;
            let resident = {
                let runtime = owner.runtime.lock().await;
                let actors = runtime.current_live_creature_census().map_err(debug)?;
                assert_eq!(actors.len(), 1);
                actors[0]
            };
            assert_eq!(
                owner
                    .move_loop_item(actor, command(DIRECT_MOVE), request)
                    .await,
                LoopMoveResult::Committed
            );
            {
                let runtime = owner.runtime.lock().await;
                let mut spawned = Vec::new();
                for creature in runtime.current_live_creature_census().map_err(debug)? {
                    assert!(
                        runtime.matches_live_creature_identity(creature, room.demon.as_bytes())
                    );
                    if creature != resident {
                        let at = runtime
                            .read_actor_position(creature)
                            .map_err(debug)?
                            .position();
                        assert_eq!(at.floor, i16::from(room.z));
                        spawned.push((u16::try_from(at.x)?, u16::try_from(at.y)?));
                    }
                }
                let mut expected = room.spawns;
                expected.sort_unstable();
                spawned.sort_unstable();
                assert_eq!(spawned, expected);
            }
            let reset: bool = sqlx::query_scalar(
                "SELECT p.reset_at BETWEEN r.created_at + interval '2 hours'
                                       AND r.created_at + interval '2 hours 1 second'
                 FROM game_parchment_removals p JOIN game_item_loop_move_receipts r
                   ON r.transaction_id=p.move_transaction_id",
            )
            .fetch_one(&h.pool)
            .await?;
            assert!(reset);
            journey::claims(h, &player, &[], 0).await?;
            assert!(journey::rewards(h, &player).await?.is_empty());
            // Fandom Parchment Room Quest, revision 1090710, requires Premium.
            owner.premium_coordinator = None;
            journey::use_expect(owner, &mut player, &target, UseDisposition::Rejected).await?;
            journey::claims(h, &player, &[], 0).await?;
            assert!(journey::rewards(h, &player).await?.is_empty());
            owner.premium_coordinator = Some(&premium);
            journey::use_expect(owner, &mut player, &target, UseDisposition::Committed).await?;
            // Reward-only quest. Its durable completion is the personal once-claim.
            journey::claims(h, &player, &[claim], 0).await?;
            let rewards = journey::rewards(h, &player).await?;
            let [bag] = rewards.as_slice() else {
                return Err("expected one reward bag".into());
            };
            assert_eq!(
                (bag.0.as_str(), bag.1.as_str(), bag.2, bag.3),
                (claim, "oteryn:item.tibia.i2853", 1, None)
            );
            let contents: Vec<(String, i64, i32)> = sqlx::query_as(
            "SELECT i.definition_production_key,i.quantity,COALESCE(k.key_number,0)
             FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id)
             LEFT JOIN game_item_keys k USING(item_instance_id)
             WHERE e.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY e.placement_ordinal LIMIT 9"
            )
            .bind(&bag.4)
            .fetch_all(&h.pool)
            .await?;
            // Crystal 201189f8, data-global/startup/tables/chest.lua:1161-1169.
            assert_eq!(
                contents,
                [
                    ("oteryn:item.tibia.i2972".into(), 1, 6010),
                    ("oteryn:item.tibia.i3114".into(), 1, 0),
                    ("oteryn:item.tibia.i3034".into(), 2, 0),
                    ("oteryn:item.tibia.i3049".into(), 1, 0),
                    ("oteryn:item.tibia.i3115".into(), 1, 0),
                ]
            );
            journey::use_expect(owner, &mut player, &target, UseDisposition::NothingToUse).await?;
            assert_eq!(journey::rewards(h, &player).await?, rewards);
            Ok(())
        },
    )
}
