//! Earn the referral and assignment before entering the thieves' cellar.
//! The tiger switch, wall light and tapestry in s3 have no dispatch bindings.
use super::{
    TestResult,
    fixture::id,
    m39_bone_journey_fixtures::{carried, stage},
    quest_world_callbacks_fixtures::callback,
    the_way_of_the_monk_journey_fixtures::{self, Journey},
};
use crate::gameplay_transport::{
    connection::{FreshAdmissionAuthority, UseCommand},
    item_move::{LoopMove, LoopMoveResult, LoopTarget},
    item_view::ItemKey,
};
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};
use oteryn_protocol_oteryn::{
    actor_spell::SpellTargetPosition,
    item_view::WorldTilePosition,
    npc_service::{NpcIntentDisposition, NpcTalkIntent},
    world_object::{UseDisposition, UseIntent, UseTarget},
    world_spatial::StepDirection::{North, West},
    world_spatial_entities::EntityRef,
};

fn placement(npc: &str) -> TestResult<Position> {
    let row = super::npc_placement_fixtures::published(npc)?.ok_or("NPC placement")?;
    let cell = &row["cell"];
    Ok(Position {
        x: serde_json::from_value(cell["x"].clone())?,
        y: serde_json::from_value(cell["y"].clone())?,
        floor: -serde_json::from_value::<i8>(cell["floor"].clone())?,
    })
}

#[test]
fn nomads_land_referral_to_cellar_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let a = placement("oteryn:npc.arito")?;
    let m = placement("oteryn:npc.muhad")?;
    let entrance = callback("nomads-land-entrance")?;
    let passage = callback("nomads-land-cave-passage")?;
    let pillar = callback("nomads-land-pillar")?;
    let water = entrance.selector.native.as_ref().ok_or("water")?.position;
    let landing = passage.teleport.ok_or("cave")?;
    let rock = pillar.selector.native.as_ref().ok_or("pillar")?;
    let p = rock.position;
    let ordinal = rock.ordinal;
    let cellar = pillar.teleport.ok_or("cellar")?;
    let areas = [a, m, water, landing, p, cellar]
        .map(|pos| (pos.x, pos.y))
        .to_vec();
    the_way_of_the_monk_journey_fixtures::run(
        "nomads_land_referral_to_cellar_postgres",
        "oteryn:quest.tibia_tales",
        areas,
        async move |j| {
            let [arito, muhad] = super::questl2_fixture::install_at(
                &j.owner,
                &j.admitted,
                ["oteryn:npc.arito", "oteryn:npc.muhad"],
                [a, m],
            )
            .await?;
            let task = &pillar.storage[0].track;
            let used = &pillar.storage[1].track;
            let beside = |pos: Position| Position {
                y: pos.y + 1,
                ..pos
            };
            j.seat(beside(p)).await?;
            j.use_at(p, ordinal, UseDisposition::Rejected).await?;
            assert_eq!(j.position().await?, beside(p));
            assert_eq!(stage(j.h, used).await?, None);

            // Premium is supplied by Journey. Bring the list, scimitar and filled vessel.
            let sword = &entrance.offerings[0];
            super::worn_gear_fixtures::seed_in_the_backpack(
                j.h,
                &[
                    (90, "oteryn:item.tibia.i7533", 20),
                    (91, &sword.item, 30),
                    (92, "oteryn:item.tibia.i2873", 40),
                ],
            )
            .await?;
            let mut tx = j.h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            let filled = sqlx::query(
                "INSERT INTO game_item_fluid_states
                 SELECT item_instance_id,world_id,$2,minted_transaction_id
                 FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
            )
            .bind(id(92).as_slice())
            .bind(i16::from(
                entrance.effects.pour_fluid.ok_or("water subtype")?,
            ))
            .execute(&mut *tx)
            .await?;
            assert_eq!(filled.rows_affected(), 1);
            tx.commit().await?;

            assert_eq!(carried(j.h, 7533).await?, 1);
            assert!(
                j.owner
                    .session_premium_gate(j.admitted.game_session_id)
                    .await
                    .premium_current()
            );
            j.seat(beside(a)).await?;
            converse(j, arito, 10, &["hi", "nomads", "yes"]).await?;
            assert_eq!(stage(j.h, task).await?, Some(1));
            enter(j, &entrance, &passage).await?;
            j.seat(beside(m)).await?;
            converse(j, muhad, 110, &["hi", "mission", "arito", "yes"]).await?;
            assert_eq!(stage(j.h, task).await?, Some(1));
            converse(j, muhad, 114, &["yes"]).await?;
            assert_eq!(stage(j.h, task).await?, Some(2));
            assert_eq!(stage(j.h, &format!("{task}_door")).await?, Some(1));
            // The no-casket ending still requires a completed trip through the hideout.
            let before = carried(j.h, 3035).await?;
            assert_eq!(carried(j.h, 7527).await?, 0);
            // Muhad, like the donor, does not answer "casket" before that trip.
            let silent = super::classic_quests_fixtures::talk_expecting(
                &mut j.owner,
                &j.admitted,
                muhad,
                115,
                "casket",
                NpcIntentDisposition::Ok,
            )
            .await?;
            assert!(silent.is_empty(), "{silent:?}");
            assert_eq!(carried(j.h, 3035).await?, before);
            assert_eq!(
                stage(
                    j.h,
                    "oteryn:quest-progress/authored/nomads_land_quest/returned"
                )
                .await?,
                None
            );
            // Muhad has agreed to peace, but Arito has not heard the news yet.
            j.seat(beside(p)).await?;
            j.use_at(p, ordinal, UseDisposition::Rejected).await?;
            assert_eq!(j.position().await?, beside(p));
            assert_eq!(stage(j.h, used).await?, None);
            assert_eq!(stage(j.h, task).await?, Some(2));
            j.seat(beside(a)).await?;
            converse(j, arito, 120, &["hi", "yes", "acquitted"]).await?;
            assert_eq!(stage(j.h, task).await?, Some(3));
            // The active Arito callback pays Fandom's 50 platinum, separate from Muhad.
            assert_eq!(carried(j.h, 3035).await?, before + 50);
            // The paid stage leaves only Arito's ordinary answers, never a second payment.
            assert_eq!(
                j.talk(arito, &["hi", "yes", "acquitted"]).await?,
                NpcIntentDisposition::Ok
            );
            assert_eq!(stage(j.h, task).await?, Some(3));
            assert_eq!(carried(j.h, 3035).await?, before + 50);
            let payments: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_character_quest_receipts
                 WHERE transition_key='oteryn:quest-reward/nomads-land-arito-acquitted'",
            )
            .fetch_one(&j.h.pool)
            .await?;
            assert_eq!(payments, 1, "one payout receipt after replay");
            j.seat(beside(p)).await?;
            j.use_at(p, ordinal, UseDisposition::Committed).await?;
            assert_eq!(j.position().await?, cellar);
            assert_eq!(stage(j.h, used).await?, Some(1));
            assert_eq!(stage(j.h, task).await?, Some(3));
            Ok(())
        },
    )
}

// Keep the same conversation across the two confirmations. Opening another
// wire session would clear the engaged NPC before the second answer.
async fn converse(
    j: &mut Journey<'_, '_, '_>,
    npc: EntityRef,
    first: u64,
    words: &[&str],
) -> TestResult {
    let session = j.admitted.game_session_id;
    let actor = j.admitted.runtime_actor.ok_or("player")?;
    for (command_id, &text) in (first..).zip(words) {
        j.advance_clock(2)?;
        let fence = super::rotten_blood_progression_fixtures::current(&j.owner, session).await?;
        let result = j
            .owner
            .npc_talk(
                actor,
                UseCommand {
                    game_session_id: session,
                    command_id,
                    item_fence: Some(fence.item_fence()),
                },
                NpcTalkIntent {
                    npc_actor: npc,
                    text: text.into(),
                },
            )
            .await;
        assert!(!result.unknown, "unresolved {text}");
        assert_eq!(
            result.disposition,
            NpcIntentDisposition::Ok,
            "{command_id} {text}: {:?}",
            result.conversation
        );
        if text == "mission" {
            assert_eq!(
                result.conversation.ok_or("Muhad's prompt")?.lines,
                ["So who sent you to me?"]
            );
        }
    }
    Ok(())
}

async fn enter(j: &mut Journey<'_, '_, '_>, entrance: &Callback, passage: &Callback) -> TestResult {
    let target = entrance.selector.native.as_ref().ok_or("water")?.position;
    let wall = entrance
        .effects
        .target_transform
        .as_ref()
        .ok_or("wall")?
        .position;
    let portal = passage.selector.native.as_ref().ok_or("portal")?.position;
    let sword = entrance.offerings[0].position;
    j.seat(Position {
        x: wall.x,
        ..target
    })
    .await?;
    let actor = j.admitted.runtime_actor.ok_or("actor")?;
    let command = |command_id| UseCommand {
        game_session_id: j.admitted.game_session_id,
        command_id,
        item_fence: j.admitted.item_fence,
    };
    let dropped = j
        .owner
        .move_loop_item(
            actor,
            command(101),
            LoopMove {
                item: ItemKey::Instance(id(91)),
                target: LoopTarget::Ground(WorldTilePosition {
                    x: sword.x.into(),
                    y: sword.y.into(),
                    floor: sword.floor.into(),
                }),
                count: None,
                slot: None,
            },
        )
        .await;
    assert_eq!(dropped, LoopMoveResult::Committed);
    let outcome = j
        .owner
        .tame_mount(
            actor,
            command(102),
            UseIntent {
                target: UseTarget::Item(std::num::NonZeroU64::MIN),
                use_with: None,
                use_with_position: Some(SpellTargetPosition {
                    x: target.x.into(),
                    y: target.y.into(),
                    floor: -i16::from(target.floor),
                }),
                use_with_map_item: None,
            },
            Some(ItemKey::Instance(id(92))),
            None,
            false,
        )
        .await
        .map_err(|()| "pour route")?
        .ok_or("selected vessel")?;
    assert_eq!(outcome.disposition, UseDisposition::Committed);
    assert_eq!(stage(j.h, &entrance.storage[1].track).await?, Some(1));
    for direction in std::iter::repeat_n(North, usize::from(wall.y - portal.y)).chain([West, North])
    {
        j.advance_clock(1)?;
        j.owner
            .paced_step(actor, j.admitted.game_session_id, direction)
            .await;
    }
    assert_eq!(j.position().await?, passage.teleport.ok_or("cave landing")?);
    Ok(())
}
