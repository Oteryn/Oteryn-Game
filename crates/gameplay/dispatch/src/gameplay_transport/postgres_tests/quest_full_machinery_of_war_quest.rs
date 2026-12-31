//! Free account, purchased supplies and travel between sites are prepared.
//! All progress comes from Baxter and the native map USE commands.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    classic_quest_native_fixtures::{use_object, walkable},
    fixture::{Harness, debug},
    l6_world_pickups_fixtures::{NativeCrop, native_scene_with_appearances},
    quest_world_callbacks_fixtures::{input_item, scenario::quest_npc_scenario},
};
use oteryn_gameplay_quests::quest::{
    reward_callbacks::{self, RewardCallback},
    world_callbacks::{self, Callback, NativeSelector, Offering, Position},
};
use oteryn_protocol_oteryn::{npc_service::NpcIntentDisposition, world_object::UseDisposition};
use std::{sync::Arc, time::Instant};

fn commission() -> TestResult<&'static RewardCallback> {
    reward_callbacks::embedded_callbacks()?
        .iter()
        .find(|c| c.key.ends_with("/machinery-war-plans-commission"))
        .ok_or_else(|| "war plans commission".into())
}

fn baxter() -> TestResult<Position> {
    let row = super::npc_placement_fixtures::published(&commission()?.npc)?.ok_or("Baxter")?;
    let mut p: Position = serde_json::from_value(row["cell"].clone())?;
    p.floor = -p.floor;
    Ok(p)
}

#[test]
fn machinery_of_war_through_war_plans() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let name = "machinery-of-war";
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, || {
            quest_npc_scenario(
                baxter()?,
                commission()?.minimum_level,
                false,
                64,
                |owner, a, h| Box::pin(play(owner, a, h)),
            )
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

fn target(c: &Callback) -> TestResult<&NativeSelector> {
    c.selector
        .native
        .as_ref()
        .ok_or_else(|| "native control".into())
}

async fn track(h: &Harness, key: &str) -> TestResult<Option<i64>> {
    Ok(
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(key)
            .fetch_optional(&h.pool)
            .await?,
    )
}

async fn xp(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT total_experience::bigint FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
        .bind(super::fixture::id(41).as_slice()).fetch_one(&h.pool).await?)
}

async fn carried(h: &Harness, item: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT coalesce(sum(i.quantity),0)::bigint FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) WHERE i.definition_production_key=$1 AND i.lifecycle=1")
        .bind(item).fetch_one(&h.pool).await?)
}

// One crop per repair, battery, pair of towers or board. Include the other parts
// of each machine and room to stand next to the selected control.
fn crop(rows: &[&Callback]) -> TestResult<NativeCrop> {
    let p = target(rows[0])?.position;
    let region = (u8::try_from(-p.floor)?, p.x / 256, p.y / 256);
    macro_rules! region_bytes {
        ($name:literal) => {
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-",
                $name,
                ".b3"
            ))
        };
    }
    let bytes: &'static [u8] = match region {
        (7, 128, 123) => region_bytes!("z07-x128-y123"),
        (7, 128, 124) => region_bytes!("z07-x128-y124"),
        (8, 128, 124) => region_bytes!("z08-x128-y124"),
        _ => return Err("unexpected Machinery region".into()),
    };
    let (mut x0, mut y0, mut x1, mut y1) = (p.x, p.y, p.x, p.y);
    for c in rows {
        for q in std::iter::once(target(c)?.position)
            .chain(c.world_requirements.iter().map(|r| r.position))
        {
            x0 = x0.min(q.x);
            y0 = y0.min(q.y);
            x1 = x1.max(q.x);
            y1 = y1.max(q.y);
        }
    }
    Ok(NativeCrop {
        bytes,
        region,
        bounds: (x0 - 1, y0 - 1, x1 + 2, y1 + 2),
        start: (p.x, p.y + 1),
        expected: vec![],
    })
}

async fn approach(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    p: Position,
) -> TestResult {
    let at = [
        (0, 1),
        (1, 0),
        (-1, 0),
        (0, -1),
        (1, 1),
        (-1, 1),
        (1, -1),
        (-1, -1),
    ]
    .into_iter()
    .map(|(dx, dy)| Position {
        x: p.x.saturating_add_signed(dx),
        y: p.y.saturating_add_signed(dy),
        ..p
    })
    .find(|q| walkable(owner, *q))
    .ok_or_else(|| format!("no approach to {p:?}"))?;
    super::l6_native_signs_fixtures::relocate(
        owner,
        a.runtime_actor.ok_or("actor")?,
        a.game_session_id,
        at,
    )
    .await
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let request = commission()?;
    let starter = owner
        .quest_catalogue
        .as_ref()
        .and_then(|q| q.authored_bindings())
        .ok_or("bindings")?
        .reward_callbacks()
        .find(|c| c.quest == request.quest)
        .ok_or("briefing")?
        .clone();
    let callbacks = reward_callbacks::embedded_callbacks()?;
    let by_key = |key: &str| {
        callbacks
            .iter()
            .find(|c| c.key == key)
            .ok_or("Baxter callback")
    };
    let equipment = by_key("oteryn:quest-reward/machinery-equipment-report")?;
    let promotion = by_key("oteryn:quest-reward/machinery-war-hero")?;
    let independent = by_key("oteryn:quest-reward/chosen/machinery-war-plans-request")?;
    let independent_phase = &independent.storage[0].track;
    let equipment_phase = &equipment.storage[0].track;
    let rank = &promotion.storage[0].track;
    let report = callbacks
        .iter()
        .find(|c| {
            c.quest == request.quest
                && c.storage[0].track == request.storage[0].track
                && c.experience.is_some()
        })
        .ok_or("report")?;
    let rows = world_callbacks::embedded_callbacks()?;
    let board = rows
        .iter()
        .find(|c| {
            c.quest == request.quest
                && c.storage[0].track == request.storage[0].track
                && c.key
                    .ends_with("/authored-machinery-war-plans-campaign-west")
        })
        .ok_or("board")?;
    let mut groups = Vec::new();
    for gate in &request.requires {
        if &gate.track == independent_phase || &gate.track == equipment_phase {
            continue;
        }
        let mut sites: Vec<_> = rows
            .iter()
            .filter(|c| {
                c.quest == request.quest
                    && c.state_ops.first().is_some_and(|op| op.track == gate.track)
            })
            .collect();
        sites.sort_by_key(|c| &c.key);
        assert_eq!(i64::try_from(sites.len())?, gate.minimum);
        groups.push(sites);
    }
    let mut crops = Vec::new();
    let mut appearances = Vec::new();
    for group in &groups {
        if group[0].passages.is_empty() {
            crops.push(crop(group)?);
        } else {
            for c in group {
                crops.push(crop(&[*c])?);
            }
        }
        for c in group {
            appearances.extend(c.effects.transform);
            appearances.extend(c.passages.iter().filter_map(|p| p.replacement));
        }
    }
    crops.push(crop(&[board])?);
    appearances.sort_unstable();
    appearances.dedup();
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let world = native_scene_with_appearances(native, crops, &[], &appearances)?;
    let town = owner.movement_cells.clone();
    let field = Arc::new(world.movement_cells(&town).map_err(debug)?);
    super::qd_world_fixtures::select_talk_capabilities(owner, a, &[3, 4, 6, 11, 15, 18, 25])?;
    let [npc] =
        super::classic_quests_fixtures::install_positions(owner, a, [&starter.npc], [baxter()?])
            .await?;
    let start = super::l6_paradox_native_fixtures::at(owner, a).await?;
    let before = xp(h).await?;
    eprintln!("POSTGRES_DATABASE_READY {} xp={before}", starter.quest);
    assert_eq!(track(h, &starter.storage[0].track).await?, None);
    let talk = async |owner: &mut ComposedFreshAdmission<'_, '_, '_>,
                      a: &mut AdmittedSession,
                      c: &RewardCallback,
                      expected: NpcIntentDisposition|
           -> TestResult {
        owner.refresh_quest_session(a.game_session_id, false).await;
        let (status, _, _) =
            super::qengine_rewards_fixtures::wire_reward(owner, a, npc, c, false).await?;
        assert_eq!(status, expected, "{}", c.key);
        Ok(())
    };
    assert_eq!(starter.keywords[0], "orc war");
    talk(owner, a, &starter, NpcIntentDisposition::Ok).await?;
    assert_eq!(track(h, &starter.storage[0].track).await?, Some(1));
    owner.movement_cells = field.clone().into();
    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fence")?;
    let mut seed = 91;
    let mut kits = 0;
    for (group_index, group) in groups.iter().enumerate() {
        for (i, c) in group.iter().enumerate() {
            let t = target(c)?;
            approach(owner, a, t.position).await?;
            let tool = c.item_on_target.as_ref().ok_or("tool")?;
            if i == 0 && group_index == 0 {
                assert_eq!(
                    use_object(owner, a, t.position, t.ordinal).await?,
                    UseDisposition::Rejected
                );
                assert_eq!(track(h, &c.storage[0].track).await?, None);
            }
            if !tool.reusable || (group_index == 1 && i == 0) {
                let item = Offering {
                    position: t.position,
                    item: tool.item.clone(),
                    count: 1,
                };
                for _ in 0..tool.count {
                    input_item(owner, fence.item_fence(), &item, seed, true).await?;
                    seed += 1;
                }
            }
            assert_eq!(carried(h, &tool.item).await?, i64::from(tool.count));
            assert_eq!(
                use_object(owner, a, t.position, t.ordinal).await?,
                UseDisposition::Committed,
                "{}",
                c.key
            );
            assert_eq!(track(h, &c.storage[0].track).await?, Some(1), "{}", c.key);
            assert_eq!(
                track(h, &c.state_ops[0].track).await?,
                Some(i64::try_from(i + 1)?)
            );
            assert_eq!(carried(h, &tool.item).await?, i64::from(tool.reusable));
            if !tool.reusable {
                kits += i64::from(tool.count);
                assert_eq!(track(h, &c.state_ops[1].track).await?, Some(kits));
            }
        }
        eprintln!("{} done", group[0].state_ops[0].track);
    }
    owner.movement_cells = town.clone();
    super::l6_native_signs_fixtures::relocate(
        owner,
        a.runtime_actor.ok_or("actor")?,
        a.game_session_id,
        start,
    )
    .await?;
    assert_eq!(xp(h).await?, before);
    talk(owner, a, equipment, NpcIntentDisposition::Ok).await?;
    let after_equipment = before + equipment.experience.ok_or("equipment XP")?;
    assert_eq!(track(h, equipment_phase).await?, Some(1));
    assert_eq!(xp(h).await?, after_equipment);
    // The same keyword cannot pay twice or promote before the plans report.
    talk(owner, a, equipment, NpcIntentDisposition::Rejected).await?;
    assert_eq!(track(h, equipment_phase).await?, Some(1));
    assert_eq!(track(h, rank).await?, None);
    assert_eq!(xp(h).await?, after_equipment);
    let phase = &request.storage[0].track;
    assert_eq!(track(h, phase).await?, None);
    talk(owner, a, request, NpcIntentDisposition::Ok).await?;
    assert_eq!(track(h, phase).await?, Some(1));
    assert_eq!(track(h, independent_phase).await?, None);
    owner.movement_cells = field.into();
    let t = target(board)?;
    approach(owner, a, t.position).await?;
    assert_eq!(
        use_object(owner, a, t.position, t.ordinal).await?,
        UseDisposition::Committed
    );
    assert_eq!(track(h, phase).await?, Some(2));
    owner.movement_cells = town;
    super::l6_native_signs_fixtures::relocate(
        owner,
        a.runtime_actor.ok_or("actor")?,
        a.game_session_id,
        start,
    )
    .await?;
    assert_eq!(xp(h).await?, after_equipment);
    talk(owner, a, report, NpcIntentDisposition::Ok).await?;
    let award = report.experience.ok_or("XP")?;
    assert_eq!(track(h, phase).await?, Some(3));
    assert_eq!(xp(h).await?, after_equipment + award);
    talk(owner, a, report, NpcIntentDisposition::Rejected).await?;
    assert_eq!(track(h, phase).await?, Some(3));
    assert_eq!(xp(h).await?, after_equipment + award);
    assert_eq!(track(h, independent_phase).await?, None);
    talk(owner, a, promotion, NpcIntentDisposition::Ok).await?;
    assert_eq!(track(h, rank).await?, Some(1));
    assert_eq!(xp(h).await?, after_equipment + award);
    Ok(())
}
