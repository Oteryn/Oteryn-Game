//! Start the mainland pilgrimage with Manop and Pema, then honour all ten shrines.
use std::sync::Arc;

use super::TestResult;
use super::fixture::{debug, id};
use super::the_way_of_the_monk_journey_fixtures::{self, Journey};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use oteryn_gameplay_quests::quest::{
    monk_shrines::{self, FINAL_TRACK, NAMES, QUEST},
    world_callbacks::{self, Callback, Position},
};
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition,
    world_object::UseDisposition::{Committed, Rejected},
    world_spatial::StepDirection::East,
};

const MANOP: Position = Position {
    x: 32057,
    y: 31898,
    floor: -4,
};
const PEMA: Position = Position {
    x: 33603,
    y: 31468,
    floor: -7,
};

#[test]
fn the_way_of_the_monk_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let callbacks = shrines()?;
    let entry = portal("blue-valley-5")?;
    let mut areas = vec![(MANOP.x, MANOP.y), (PEMA.x, PEMA.y), (entry.0.x, entry.0.y)];
    for callback in &callbacks {
        let p = callback
            .selector
            .position
            .ok_or("mainland shrine coordinates")?;
        areas.push((p.x, p.y));
    }
    the_way_of_the_monk_journey_fixtures::run(
        "the_way_of_the_monk_full_journey",
        QUEST,
        areas,
        play,
    )
}

fn shrines() -> TestResult<Vec<Callback>> {
    let callbacks = world_callbacks::load()?;
    NAMES
        .iter()
        .map(|name| {
            callbacks
                .iter()
                .find(|row| {
                    row.quest == QUEST && row.key == format!("oteryn:quest-callback/monk-{name}")
                })
                .cloned()
                .ok_or_else(|| format!("mainland shrine {name}").into())
        })
        .collect()
}

fn portal(name: &str) -> TestResult<(Position, Position)> {
    let callback = super::quest_world_callbacks_fixtures::callback(name)?;
    Ok((
        callback.selector.position.ok_or("crystal sphere source")?,
        callback.teleport.ok_or("crystal sphere destination")?,
    ))
}

async fn play(j: &mut Journey<'_, '_, '_>) -> TestResult {
    let callbacks = shrines()?;
    let fence = j
        .owner
        .current_quest_fence(j.admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("pilgrim fence")?;
    let formula = j
        .owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.training_formula())
        .ok_or("Monk vocation formula")?;
    let before = DurableBuildState::default();
    let after = convert_vocation(formula, &before, "monk").map_err(debug)?;
    j.owner
        .revision_sequencer
        .acquire(fence.character_id)
        .await
        .commit_build(
            j.owner.root,
            j.owner.character,
            j.owner.holder,
            fence,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(92)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before,
                after,
                pruned_stance: None,
            },
            formula,
            None,
        )
        .await
        .map_err(debug)?;

    let [manop, pema] = super::questl2_fixture::install_at(
        &j.owner,
        &j.admitted,
        ["oteryn:npc.ambassador_manop", "oteryn:npc.enpa_deia_pema"],
        [MANOP, PEMA],
    )
    .await?;
    assert!(j.journal().await?.is_none());
    assert!(j.inventory().await?.is_empty());
    assert!(j.claim_keys().await?.is_empty());

    let manop_contact = Position {
        x: MANOP.x - 1,
        ..MANOP
    };
    j.seat(Position {
        x: manop_contact.x - 1,
        ..manop_contact
    })
    .await?;
    j.step(East).await?;
    assert_eq!(j.position().await?, manop_contact);
    assert_eq!(
        j.talk(manop, &["hi", "pilgrimage"]).await?,
        NpcIntentDisposition::Ok
    );
    assert_log(j, 0, false, "invited").await?;

    let pema_contact = Position {
        y: PEMA.y + 1,
        ..PEMA
    };
    let (entry, blue_valley) = portal("blue-valley-5")?;
    j.seat(Position {
        x: entry.x - 1,
        ..entry
    })
    .await?;
    j.use_at(entry, object_ordinal(j, entry, 50310)?, Committed)
        .await?;
    assert_eq!(j.position().await?, blue_valley);
    assert_log(j, 0, false, "invited").await?;

    j.seat(pema_contact).await?;
    assert_eq!(
        j.talk(pema, &["hi", "pilgrimage"]).await?,
        NpcIntentDisposition::Ok
    );
    assert_log(j, 0, false, "0/10").await?;
    let (sphere, targuna) = portal("blue-valley-2")?;
    j.seat(Position {
        x: sphere.x + 1,
        ..sphere
    })
    .await?;
    j.use_at(sphere, object_ordinal(j, sphere, 49948)?, Committed)
        .await?;
    assert_eq!(j.position().await?, targuna);
    assert_log(j, 0, false, "0/10").await?;

    let max_level = callbacks
        .iter()
        .filter_map(|row| row.minimum_level)
        .max()
        .ok_or("shrine levels")?;
    super::qengine_outfit_stories_fixtures::earn_level(
        &j.owner,
        &j.admitted,
        j.owner.character,
        max_level,
    )
    .await?;
    let initial_xp = xp(j).await?;
    let initial_points = wheel_points(j).await?;
    let mut expected_xp = initial_xp;
    let mut items = Vec::new();
    let mut claims = Vec::new();
    let mut spells = Vec::new();

    let wrong = &callbacks[1];
    let (p, ordinal) = shrine(j, wrong)?;
    j.seat(Position { x: p.x - 1, ..p }).await?;
    j.use_at(p, ordinal, Rejected).await?;
    assert_log(j, 0, false, "0/10").await?;
    assert_eq!(xp(j).await?, initial_xp);

    for (index, (name, callback)) in NAMES.iter().zip(&callbacks).enumerate() {
        let (p, ordinal) = shrine(j, callback)?;
        j.seat(Position { x: p.x - 1, ..p }).await?;
        j.use_at(p, ordinal, Committed).await?;
        j.owner
            .refresh_quest_session(j.admitted.game_session_id, false)
            .await;
        assert_log(j, index + 1, false, &format!("{}/10", index + 1)).await?;
        expected_xp += callback.experience.ok_or("shrine XP")?;
        assert_eq!(xp(j).await?, expected_xp, "{name} XP");
        let reward = callback.monk_reward.as_ref().ok_or("shrine reward")?;
        if let Some(item) = reward.item_source_id {
            items.push((format!("oteryn:item.tibia.i{item}"), 1));
            items.sort_unstable();
            claims.push(format!("oteryn:reward-claim.monk-{name}"));
            claims.sort_unstable();
        }
        if let Some(spell) = &reward.learn_spell {
            spells.push(spell.clone());
            spells.sort_unstable();
        }
        assert_eq!(j.inventory().await?, items, "{name} custody");
        assert_eq!(j.claim_keys().await?, claims, "{name} claims");
    }

    j.seat(pema_contact).await?;
    assert_eq!(
        j.talk(pema, &["hi", "pilgrimage"]).await?,
        NpcIntentDisposition::Ok
    );
    let final_points =
        initial_points + monk_shrines::final_points().ok_or("final promotion points")?;
    assert_eq!(wheel_points(j).await?, final_points);
    j.reconnect().await?;
    assert_eq!(j.position().await?, pema_contact);

    assert_log(j, NAMES.len(), true, "reported").await?;
    assert_eq!(wheel_points(j).await?, final_points);
    assert_eq!(xp(j).await?, expected_xp);
    assert_eq!(j.inventory().await?, items);
    assert_eq!(j.claim_keys().await?, claims);
    let entitlements: Vec<(String, String)> = sqlx::query_as(
        "SELECT claim_key,state::text FROM game_character_monk_reward_entitlements ORDER BY claim_key",
    ).fetch_all(&j.h.pool).await?;
    assert_eq!(
        entitlements,
        claims
            .iter()
            .map(|key| (key.clone(), "DELIVERED".to_owned()))
            .collect::<Vec<_>>()
    );
    let learned: Vec<String> =
        sqlx::query_scalar("SELECT spell_key FROM game_character_known_spells ORDER BY spell_key")
            .fetch_all(&j.h.pool)
            .await?;
    assert_eq!(learned, spells);
    let pending_xp: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_xp_obligations WHERE transition_key LIKE 'oteryn:quest-callback/monk-%'",
    ).fetch_one(&j.h.pool).await?;
    assert_eq!(pending_xp, 0);
    let titles: Vec<i16> =
        sqlx::query_scalar("SELECT title FROM game_character_titles ORDER BY title")
            .fetch_all(&j.h.pool)
            .await?;
    assert_eq!(titles, [5]);
    let achievements: Vec<String> = sqlx::query_scalar(
        "SELECT achievement_key FROM game_account_achievements ORDER BY achievement_key",
    )
    .fetch_all(&j.h.pool)
    .await?;
    assert_eq!(achievements, ["oteryn:achievement/hope_of_the_merudri"]);

    assert_eq!(
        j.talk(pema, &["hi", "pilgrimage"]).await?,
        NpcIntentDisposition::Ok
    );
    let (guidance, ordinal) = shrine(j, &callbacks[0])?;
    j.seat(Position {
        x: guidance.x - 1,
        ..guidance
    })
    .await?;
    j.use_at(guidance, ordinal, Rejected).await?;
    assert_eq!(j.claim_keys().await?, claims);
    assert_eq!(j.inventory().await?, items);
    assert_eq!(xp(j).await?, expected_xp);
    assert_eq!(wheel_points(j).await?, final_points);
    let completion: Vec<String> = sqlx::query_scalar(
        "SELECT transition_key FROM game_character_quest_receipts WHERE quest_key=$1 AND completes",
    )
    .bind(QUEST)
    .fetch_all(&j.h.pool)
    .await?;
    assert_eq!(completion, [monk_shrines::FINISH]);
    let report: i64 =
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(FINAL_TRACK)
            .fetch_one(&j.h.pool)
            .await?;
    assert_eq!(report, 1);
    j.assert_completed_log_on_wire().await
}

fn shrine(j: &Journey<'_, '_, '_>, callback: &Callback) -> TestResult<(Position, u8)> {
    let p = callback.selector.position.ok_or("shrine cell")?;
    let appearance = callback.selector.appearance.ok_or("shrine appearance")?;
    Ok((p, object_ordinal(j, p, appearance)?))
}

fn object_ordinal(j: &Journey<'_, '_, '_>, p: Position, appearance: u16) -> TestResult<u8> {
    let map = j.owner.bundle_map().ok_or("pilgrimage map")?;
    let tile = map
        .overlay
        .base()
        .tile(p.x, p.y, p.floor)
        .ok_or("pilgrimage object tile")?;
    super::qc_pinned_world::ordinal(tile, appearance, None)
}

async fn assert_log(
    j: &Journey<'_, '_, '_>,
    count: usize,
    completed: bool,
    text: &str,
) -> TestResult {
    let line = j.journal().await?.ok_or("visible pilgrimage log line")?;
    assert_eq!(line.completed, completed);
    assert_eq!(line.missions.len(), count + 1);
    assert_eq!(line.missions[0].name, "The Three-Fold Path");
    assert!(line.missions[0].text.contains(text), "{line:?}");
    for (mission, name) in line.missions[1..].iter().zip(NAMES) {
        assert_eq!(mission.name.to_lowercase(), format!("shrine of {name}"));
        assert!(mission.done);
    }
    Ok(())
}

async fn xp(j: &Journey<'_, '_, '_>) -> TestResult<i64> {
    let fence = j
        .owner
        .current_quest_fence(j.admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("XP fence")?;
    Ok(j.h
        .root
        .read_character_progression(j.owner.character, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("pilgrim progression")?
        .total_experience
        .get())
}

async fn wheel_points(j: &Journey<'_, '_, '_>) -> TestResult<u32> {
    let data =
        oteryn_gameplay_progression::wheel_gem_data::WheelGemData::embedded().map_err(debug)?;
    let rules = Arc::new(
        crate::durability::character_wheel::WheelRuleset::from_catalogue(
            data.revision(),
            data.wheel(),
        )
        .map_err(debug)?,
    );
    let fence = j
        .owner
        .current_quest_fence(j.admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("Wheel fence")?;
    let presentation =
        j.h.root
            .read_wheel_presentation(
                j.owner.character,
                &j.h.node,
                fence.item_fence(),
                rules,
                j.owner.premium_coordinator.ok_or("Wheel Premium owner")?,
            )
            .await
            .map_err(debug)?;
    Ok(presentation.budget.unlock_points)
}
