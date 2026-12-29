//! Earn both knowledge flags on the committed mine map and ride all three platforms.
use super::{
    TestResult,
    fixture::id,
    questpc7_eligibility_fixtures::complete_parent_key,
    source_map_walk_fixtures::{Place, Walk, tile, walk_premium},
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, embedded_callbacks};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::StepDirection::{East, North, South};
use std::time::Instant;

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
fn hoist_knowledge_and_round_trip() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let entry = at(row("questpc7-hoist-entry")?)?;
    let plan = at(row("questpc7-hoist-plan")?)?;
    let bottom = at(row("formogar-hoist-3061")?)?;
    let place = Place {
        start: tile(entry.x, entry.y + 1, entry.floor),
        from: tile(plan.x, plan.y, bottom.floor),
        to: tile(bottom.x, bottom.y + 1, entry.floor),
    };
    walk_premium("formogar-hoist", place, |w| Box::pin(play(w)))?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED formogar-hoist duration={:?}",
        started.elapsed()
    );
    Ok(())
}

async fn use_once(w: &mut Walk<'_, '_, '_, '_>, c: &Callback) -> TestResult {
    let pos = at(c)?;
    let appearance = c.selector.appearance.ok_or("object appearance")?;
    let mut matches = (0..=u8::MAX).filter(|&i| w.shows(pos, i) == Some(appearance));
    let ordinal = matches.next().ok_or_else(|| format!("missing {}", c.key))?;
    assert!(matches.next().is_none());
    assert_eq!(
        w.use_object(pos, ordinal).await?,
        UseDisposition::Committed,
        "{}",
        c.key
    );
    for effect in &c.storage {
        assert_eq!(w.track(&effect.track).await?, Some(effect.set));
    }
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
    let control = row("questpc7-hoist-control")?;
    let top = at(row("formogar-hoist-3059")?)?;
    let middle = at(row("formogar-hoist-3060")?)?;
    let bottom = at(row("formogar-hoist-3061")?)?;
    let programme = &entry.storage[0].track;
    let gate = entry.requirements.as_ref().ok_or("entry gate")?;
    let [parent] = gate.completed_quests.as_slice() else {
        return Err("expected one prerequisite".into());
    };
    assert!(gate.premium);
    assert_eq!(gate.min_level, 0);
    w.step(North).await?;
    assert_eq!(w.track(programme).await?, None);
    // Only the foreign Ice Islands completion is prepared through the fenced writer.
    complete_parent_key(w.owner, w.admitted, parent).await?;
    w.step(North).await?;
    assert!(w.is_at(at(entry)?).await?);
    assert_eq!(w.track(programme).await?, Some(0));
    w.step(North).await?;
    use_once(w, plan).await?;
    assert_eq!(w.track(programme).await?, Some(1));
    let chest = at(plan)?;
    for _ in chest.y + 1..top.y {
        w.step(South).await?;
    }
    w.step(East).await?;
    use_once(w, instructions).await?;
    assert_eq!(w.track(programme).await?, Some(2));
    for c in [plan, instructions] {
        assert_eq!(w.track(&c.storage[1].track).await?, Some(1));
    }
    w.step(East).await?;
    w.step(East).await?;
    assert!(w.is_at(middle).await?);
    // The original lever setting returns to the top.
    w.step(South).await?;
    w.step(North).await?;
    assert!(w.is_at(top).await?);
    w.step(South).await?;
    w.step(North).await?;
    assert!(w.is_at(middle).await?);
    assert_eq!(completion(w, entry).await?, None);
    use_once(w, control).await?;
    assert_eq!(w.track(programme).await?, Some(3));
    let revision = completion(w, entry).await?.ok_or("missing completion")?;
    // Fresh command and current object revision, distinct from a wire retry.
    let lever = at(control)?;
    let ordinal = (0..=u8::MAX)
        .find(|&i| w.shows(lever, i) == control.selector.appearance)
        .ok_or("lever")?;
    assert_eq!(
        w.use_object(lever, ordinal).await?,
        UseDisposition::Rejected
    );
    for landing in [bottom, middle] {
        w.step(South).await?;
        w.step(North).await?;
        assert!(w.is_at(landing).await?);
    }
    assert_eq!(completion(w, entry).await?, Some(revision));
    assert_eq!(w.track(programme).await?, Some(3));
    Ok(())
}
