//! The native survey chest is already a reward claim. Exercise the collision on the
//! actual mine region, where the placement retains its unique ID.
use super::{
    TestResult,
    fixture::id,
    questpc7_eligibility_fixtures::complete_parent_key,
    source_map_walk_fixtures::{Place, Walk, tile, walk_premium},
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, embedded_callbacks};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::StepDirection::North;
use std::time::Instant;

// Crystal 201189f8 startup/tables/chest.lua:2299 and corpse.lua:86-90.
const CHEST: TilePos = tile(32154, 31116, -9);
const BONES: TilePos = tile(32211, 31273, -10);

fn row(name: &str) -> TestResult<&'static Callback> {
    embedded_callbacks()?
        .iter()
        .find(|c| c.key.rsplit('/').next() == Some(name))
        .ok_or_else(|| format!("missing {name}").into())
}

fn at(c: &Callback) -> TestResult<TilePos> {
    let p = c.selector.position.ok_or("unbound hoist selector")?;
    Ok(tile(p.x, p.y, p.floor))
}

#[test]
fn hoist_entry_and_plan_chest_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let entry = at(row("questpc7-hoist-entry")?)?;

    let place = Place {
        start: tile(entry.x, entry.y + 1, entry.floor),
        from: tile(CHEST.x, CHEST.y, BONES.floor),
        to: tile(BONES.x, BONES.y + 1, entry.floor),
    };
    walk_premium("formogar-hoist", place, |w| Box::pin(play(w)))?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED formogar-hoist duration={:?}",
        started.elapsed()
    );
    Ok(())
}

async fn completion(w: &Walk<'_, '_, '_, '_>, c: &Callback) -> TestResult<Option<String>> {
    Ok(sqlx::query_scalar("SELECT completed_character_revision::text FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 AND completed_character_revision IS NOT NULL")
        .bind(id(41).as_slice()).bind(&c.quest).fetch_optional(&w.h.pool).await?)
}

async fn play(w: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    let version: String = sqlx::query_scalar("SHOW server_version")
        .fetch_one(&w.h.pool)
        .await?;
    eprintln!("POSTGRES_STARTED formogar-hoist version={version}");
    let entry = row("questpc7-hoist-entry")?;
    let plan = row("questpc7-hoist-plan")?;
    let instructions = row("questpc7-hoist-instructions")?;
    let marker = at(entry)?;
    let programme = &entry.storage[0].track;
    let gate = entry.requirements.as_ref().ok_or("entry gate")?;
    let [parent] = gate.completed_quests.as_slice() else {
        return Err("expected one prerequisite".into());
    };
    assert!(gate.premium);
    assert_eq!(gate.min_level, 0);
    w.step(North).await?;
    assert_eq!(w.track(programme).await?, None);
    assert!(w.is_at(tile(marker.x, marker.y + 1, marker.floor)).await?);
    // Only the foreign Ice Islands completion is prepared through the fenced writer.
    complete_parent_key(w.owner, w.admitted, parent).await?;
    w.step(North).await?;
    assert!(w.is_at(at(entry)?).await?);
    assert_eq!(w.track(programme).await?, Some(0));
    w.step(North).await?;
    let chest = CHEST;
    let appearance = 2472;
    let mut claims = super::quest_catalogue_chests_fixtures::cases()?
        .into_iter()
        .filter(|c| {
            c.servable
                && c.position == (chest.x, chest.y, chest.floor)
                && c.appearance == appearance
        });
    let claim = claims.next().ok_or("missing competing native claim")?;
    assert!(claims.next().is_none());
    assert!(
        claim
            .claim
            .ends_with(".shardsof_ancient_winters.formorgar_mines")
    );
    let map = w.owner.bundle_map().ok_or("mine map")?;
    let ordinal = super::qc_pinned_world::ordinal(
        map.overlay
            .base()
            .tile(chest.x, chest.y, chest.floor)
            .ok_or("survey chest")?,
        appearance,
        Some(claim.unique),
    )?;
    // A new command after the first claim must neither pay twice nor reveal a plan.
    let mut bag_id = None;
    let fence = w.admitted.item_fence.ok_or("item fence")?;
    for expected in [UseDisposition::Committed, UseDisposition::NothingToUse] {
        assert_eq!(w.use_object(chest, ordinal).await?, expected);
        let bag =
            w.h.root
                .read_character_backpack(w.owner.character, fence.character_id)
                .await
                .map_err(super::fixture::debug)?
                .ok_or("backpack")?;
        let [reward] = bag.entries.as_slice() else {
            return Err("expected only the competing bag".into());
        };
        let item = &reward.item;
        assert_eq!(item.definition.production_key, claim.root);
        assert_eq!(item.quantity, claim.quantity);
        assert_eq!(
            *bag_id.get_or_insert(item.item_instance_id),
            item.item_instance_id
        );
        let contents: Vec<(String, i64)> = sqlx::query_as(
            "SELECT i.definition_production_key, i.quantity
             FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id)
             WHERE e.parent_item_instance_id=encode($1,'hex')::uuid
             ORDER BY e.placement_ordinal",
        )
        .bind(item.item_instance_id.as_slice())
        .fetch_all(&w.h.pool)
        .await?;
        assert_eq!(contents.len(), claim.contents.len());
        for ((key, qty), (want, count, _)) in contents.iter().zip(&claim.contents) {
            assert_eq!((key, qty), (want, count));
        }
        let paid: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_reward_claims WHERE claim_production_key=$1",
        )
        .bind(&claim.claim)
        .fetch_one(&w.h.pool)
        .await?;
        assert_eq!(paid, 1);
        assert_eq!(w.track(programme).await?, Some(0));
        for clue in [plan, instructions] {
            assert_eq!(w.track(&clue.storage[1].track).await?, None);
        }
        assert_eq!(completion(w, entry).await?, None);
    }
    // Travel between the two distant mine sites. No hoist progress is seeded.
    w.stand(tile(BONES.x, BONES.y + 1, BONES.floor)).await?;
    assert_eq!(w.shows(BONES, 2), Some(4285));
    assert_eq!(w.use_object(BONES, 2).await?, UseDisposition::Committed);
    assert_eq!(w.track(programme).await?, Some(1));
    assert_eq!(w.track(&plan.storage[1].track).await?, Some(1));
    assert_eq!(w.track(&instructions.storage[1].track).await?, None);
    assert_ne!(w.use_object(BONES, 2).await?, UseDisposition::Committed);
    assert_eq!(w.track(programme).await?, Some(1));
    let fittings = at(instructions)?;
    w.stand(tile(fittings.x - 1, fittings.y, fittings.floor))
        .await?;
    assert_eq!(w.use_object(fittings, 1).await?, UseDisposition::Committed);
    assert_eq!(w.track(programme).await?, Some(2));
    assert_eq!(w.track(&instructions.storage[1].track).await?, Some(1));
    let control = at(row("questpc7-hoist-control")?)?;
    w.step(oteryn_protocol_oteryn::world_spatial::StepDirection::East)
        .await?;
    w.step(oteryn_protocol_oteryn::world_spatial::StepDirection::East)
        .await?;
    assert!(
        w.is_at(tile(control.x + 1, control.y, control.floor))
            .await?
    );
    assert_eq!(w.use_object(control, 2).await?, UseDisposition::Committed);
    assert_eq!(w.track(programme).await?, Some(3));
    assert!(completion(w, entry).await?.is_some());
    Ok(())
}
