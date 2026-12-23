use super::classic_quests_fixtures::{install_published, travel};
use super::fixture::{Harness, debug};
use super::qengine_outfit_stories_fixtures::seed_quest_prerequisites;
use super::quest_world_callbacks_fixtures::{local, native_journal_description_and_resume, wire};
use super::questpc8_authored_programmes_fixtures::{object_target, step, use_target};
use super::shards_research_fixtures::{
    enable_native_views, equip_diving_helmet, grant_diving_helmet, interact_from, quantity, speak_quest_wire,
};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::{
    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
    encode_step_intent,
};

pub(super) const VARIANT: &str = "lovers";
pub(super) const START: Position = at(33729, 32827, -4);
const TARISU: Position = at(33798, 32860, -6);
const VORTEX_APPROACH: Position = at(33884, 32742, -7);
const VORTEX_LANDING: Position = at(33884, 32740, -8);
const SHELL: Position = at(33889, 32735, -8);
const SHELL_APPROACH: Position = at(33888, 32736, -8);
const GEYSER: Position = at(33883, 32739, -8);
const GEYSER_APPROACH: Position = at(33883, 32740, -8);
const WOOD: Position = at(33810, 32760, -6);
const WOOD_APPROACH: Position = at(33811, 32760, -6);
const FLAMES: Position = at(33823, 32777, -6);
const FLAME_APPROACH: Position = at(33822, 32776, -6);
const POND: Position = at(33789, 32671, -7);
const POND_APPROACH: Position = at(33788, 32671, -7);
const PEARL: u32 = 39134;
const SPLINT: u32 = 39144;
const BURNING_SPLINT: u32 = 39137;
const BLESSED_WATER: u32 = 39145;
const QUEST: &str = "oteryn:quest.within_the_tides_quest";
const TRACK: &str = "oteryn:quest-progress/authored/within-the-tides/";

const fn at(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    super::qc_pinned_world::crop(
        native,
        START,
        &[
            TARISU,
            VORTEX_APPROACH,
            VORTEX_LANDING,
            SHELL,
            SHELL_APPROACH,
            GEYSER_APPROACH,
            WOOD,
            WOOD_APPROACH,
            FLAMES,
            FLAME_APPROACH,
            POND,
            POND_APPROACH,
        ],
    )
}

pub(super) async fn use_source(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    target: Position,
    ordinal: u8,
) -> TestResult<UseDisposition> {
    let source = object_target(
        owner,
        TilePos { x: target.x, y: target.y, floor: target.floor },
        ordinal,
    )?;
    let command = admitted.continuity.next_command_id;
    use_target(owner, admitted, command, &source).await
}

async fn assert_at(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    expected: Position,
) -> TestResult {
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(admitted.runtime_actor.ok_or("Candra's courier")?)
            .map_err(debug)?
            .position(),
        local(expected),
    );
    Ok(())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    enable_native_views(owner, admitted)?;
    let pin = owner
        .quest_catalogue
        .as_ref()
        .and_then(|cat| cat.definition_hash(QUEST))
        .ok_or("Within the Tides quest pin")?;
    seed_quest_prerequisites(h, owner, admitted, &[(format!("{TRACK}story"), 7)], 131)
        .await?;
    super::qc_pinned_world::seed_unfinished_state(h, QUEST, &oteryn_world_bundle::npc::hex(&pin)).await?;
    owner.refresh_quest_session(admitted.game_session_id, false).await;

    let (bundle, _) = super::qc_pinned_world::artifact()?;
    let npcs = oteryn_world_bundle::bundle::visit(&bundle, |_, _| Ok(()))?.npcs;
    let [candra, tarisu] =
        install_published(owner, admitted, ["oteryn:npc.candra", "oteryn:npc.tarisu"], &npcs).await?;
    for (npc, position, keywords) in [
        (candra, START, &["hi", "mission", "yes"][..]),
        (tarisu, TARISU, &["hi", "mission", "mission"]),
    ] {
        travel(owner, admitted, position).await?;
        speak_quest_wire(owner, admitted, npc, keywords).await?;
    }

    let omens = || {
        sqlx::query_scalar::<_, i64>(
            "SELECT coalesce((SELECT value FROM game_character_quest_tracks WHERE track_key=$1),0)",
        ).bind(format!("{TRACK}lovers-candra-omens")).fetch_one(&h.pool)
    };
    assert_eq!(omens().await?, 1);

    travel(owner, admitted, VORTEX_APPROACH).await?;
    grant_diving_helmet(owner, admitted, VORTEX_APPROACH, 837).await?;
    let command = admitted.continuity.next_command_id;
    let reply = wire(
        owner,
        admitted,
        command,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        encode_step_intent(StepDirection::North),
    )
    .await?;
    // The refused StepIn enters the vortex and returns to fromPosition in the same STEP.
    assert_eq!(decode_step_result(&reply).map_err(debug)?, StepDisposition::Moved);
    assert_at(owner, admitted, VORTEX_APPROACH).await?;
    equip_diving_helmet(owner, admitted, h, 3659).await?;
    let equipped: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_character_equipment_slots e
         JOIN game_item_instances i USING (item_instance_id)
         WHERE e.slot=1 AND i.definition_production_key='oteryn:item.tibia.i5460' AND i.lifecycle=1)",
    )
    .fetch_one(&h.pool)
    .await?;
    assert!(equipped);

    owner.clock_origin = owner.clock_origin.checked_sub(std::time::Duration::from_secs(2))
        .ok_or("pearl vortex movement clock")?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::North).await?;
    assert_at(owner, admitted, VORTEX_LANDING).await?;
    travel(owner, admitted, SHELL_APPROACH).await?;
    assert_eq!(use_source(owner, admitted, SHELL, 2).await?, UseDisposition::Committed);
    assert_eq!(use_source(owner, admitted, SHELL, 2).await?, UseDisposition::Rejected);
    assert_eq!(quantity(h, owner, PEARL).await?, 1);
    travel(owner, admitted, GEYSER_APPROACH).await?;
    assert_eq!(use_source(owner, admitted, GEYSER, 3).await?, UseDisposition::Committed);
    assert_at(owner, admitted, VORTEX_APPROACH).await?;

    travel(owner, admitted, POND_APPROACH).await?;
    assert_eq!(use_source(owner, admitted, POND, 1).await?, UseDisposition::Rejected);
    assert_eq!(quantity(h, owner, BLESSED_WATER).await?, 0);
    travel(owner, admitted, WOOD_APPROACH).await?;
    assert_eq!(use_source(owner, admitted, WOOD, 2).await?, UseDisposition::Committed);
    assert_eq!(quantity(h, owner, SPLINT).await?, 1);
    assert_eq!(
        interact_from(owner, admitted, SPLINT, FLAME_APPROACH, FLAMES, 4).await?,
        UseDisposition::Committed,
    );
    assert_eq!(quantity(h, owner, SPLINT).await?, 0);
    assert_eq!(quantity(h, owner, BURNING_SPLINT).await?, 1);
    assert_eq!(
        interact_from(owner, admitted, BURNING_SPLINT, POND_APPROACH, POND, 1).await?,
        UseDisposition::Committed,
    );
    assert_eq!(quantity(h, owner, BURNING_SPLINT).await?, 0);
    let pond = owner.bundle_map().ok_or("cemetery pond map")?;
    let tile = TilePos { x: POND.x, y: POND.y, floor: POND.floor };
    let visible = crate::map::view::compose_tile(&pond.overlay, &pond.facts.pinned(), tile)
        .map_err(debug)?.ok_or("thawed cemetery pond")?;
    assert!(visible.entries.iter().any(|entry| entry.facts.appearance_id == 39146));
    assert_eq!(use_source(owner, admitted, POND, 1).await?, UseDisposition::Committed);
    assert_eq!(quantity(h, owner, BLESSED_WATER).await?, 1);
    assert_eq!(use_source(owner, admitted, POND, 1).await?, UseDisposition::Rejected);

    travel(owner, admitted, START).await?;
    speak_quest_wire(owner, admitted, candra, &["hi", "mission"]).await?;
    assert_eq!(omens().await?, 2);
    assert_eq!(quantity(h, owner, PEARL).await?, 0);
    assert_eq!(quantity(h, owner, BLESSED_WATER).await?, 0);
    let journal = native_journal_description_and_resume(
        owner, admitted, "Within the Tides Quest", "Candra's Wedding Omens", true,
    ).await?;
    assert!(journal.contains("Candra has both wedding omens"), "{journal}");
    Ok(())
}
