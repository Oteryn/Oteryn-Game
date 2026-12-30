//! Vial use is a carried item command against the physical grave.
use super::super::{m39_bone_journey_fixtures::carried, questpc8_trader::prepare_item};
use super::*;
use oteryn_protocol_oteryn::world_object::UseDisposition;

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    rows: &[oteryn_gameplay_quests::quest::world_callbacks::Callback],
) -> TestResult {
    let grave = callback(rows, "survey-1")?;
    let at = grave.selector.position.ok_or("cathedral")?;
    let appearance = grave.selector.appearance.ok_or("sarcophagus")?;
    let track = "oteryn:quest-progress/quest/u12_20/grave_danger/graves/dark_cathedral";
    let mut near = at;
    near.x += 1;
    move_ritual_player(
        owner,
        a,
        super::super::quest_world_callbacks_fixtures::local(near),
    )
    .await?;
    prepare_item(owner, a, 31612, 1, 610).await?;
    assert_ne!(
        use_site_tool(owner, a, at, appearance, 31612).await?.0,
        UseDisposition::Committed
    );
    assert_eq!(carried(h, 31612).await?, 1);
    report(owner, a, "late").await?;
    assert_eq!(value(owner, a, track).await?, 1);
    assert_eq!(
        use_site_tool(owner, a, at, appearance, 31612).await?.0,
        UseDisposition::Committed
    );
    assert_eq!(value(owner, a, track).await?, 2);
    assert_at(owner, a, near).await?;
    assert_eq!(carried(h, 31612).await?, 1);
    assert_ne!(
        use_site_tool(owner, a, at, appearance, 31612).await?.0,
        UseDisposition::Committed
    );
    assert_eq!(value(owner, a, track).await?, 2);
    assert_eq!(value(owner, a, QUESTLINE).await?, 1);
    let basement = callback(rows, "survey-5")?;
    let target = basement.selector.position.ok_or("basement")?;
    let art = basement.selector.appearance.ok_or("basement grave")?;
    let approach = Position {
        x: target.x + 1,
        ..target
    };
    let go = super::super::quest_world_callbacks_fixtures::local;
    move_ritual_player(owner, a, go(approach)).await?;
    let ank = "oteryn:quest-progress/quest/u12_20/grave_danger/graves/ankrahmun";
    let credit = "oteryn:quest-progress/quest/u12_20/grave_danger/cobra_bastion/gaffir";
    assert_eq!(value(owner, a, credit).await?.max(0), 0);
    assert_ne!(
        use_site_tool(owner, a, target, art, 31612).await?.0,
        UseDisposition::Committed
    );
    assert_eq!(value(owner, a, ank).await?, 1);
    let spawn = Position {
        x: 33394,
        y: 32674,
        floor: -4,
    };
    move_ritual_player(owner, a, go(Position { x: 33393, ..spawn })).await?;
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;
    owner.refresh_quest_session(a.game_session_id, true).await;
    assert!(owner.refresh_quest_guardians(a.game_session_id).await);
    let gaffir = guardian(owner, spawn).await?.ok_or("Gaffir")?;
    super::super::questpc7_native_deaths_fixtures::lethal_creature(
        owner,
        a,
        gaffir,
        21001,
        "oteryn:creature.gaffir",
    )
    .await?;
    owner.refresh_quest_session(a.game_session_id, true).await;
    assert_eq!(value(owner, a, credit).await?, 1);
    move_ritual_player(owner, a, go(approach)).await?;
    assert_eq!(
        use_site_tool(owner, a, target, art, 31612).await?.0,
        UseDisposition::Committed
    );
    assert_eq!(value(owner, a, ank).await?, 2);
    assert_ne!(
        use_site_tool(owner, a, target, art, 31612).await?.0,
        UseDisposition::Committed
    );
    assert_eq!(carried(h, 31612).await?, 1);
    let total = "oteryn:quest-progress/quest/u12_20/grave_danger/completed_graves";
    assert_eq!(value(owner, a, total).await?, 2);
    let source = oteryn_gameplay_quests::quest::world_callbacks::load().map_err(debug)?;
    for site in ["vengoth", "ice_islands", "orclands", "femor_hills"] {
        let visit = source
            .iter()
            .find(|c| c.key.ends_with(&format!("/visit/{site}")))
            .ok_or("visit")?;
        let at = visit.selector.position.ok_or("site")?;
        let from = Position { x: at.x + 1, ..at };
        for _ in 0..2 {
            move_ritual_player(owner, a, go(from)).await?;
            walk(owner, a, at).await?;
            assert_at(owner, a, at).await?;
            assert_eq!(value(owner, a, &visit.storage[0].track).await?, 2, "{site}");
        }
    }
    assert_eq!(value(owner, a, total).await?, 6);
    for (ordinal, (suffix, name, site)) in [
        ("krule-lever", "duke_krule", "thais"),
        ("azaram-lever", "lord_azaram", "ghostlands"),
        ("boss-fight-count-vlarkorth", "count_vlarkorth", "edron"),
        ("osam-lever", "earl_osam", "cormaya"),
        (
            "boss-fight-sir-baeloc-and-sir-nictros",
            "sir_baeloc",
            "darashia",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let lever = source
            .iter()
            .find(|c| c.quest == QUEST && c.key.ends_with(suffix))
            .ok_or("knight")?;
        let encounter = lever.effects.encounter.as_ref().ok_or("room")?;
        move_ritual_player(owner, a, go(encounter.players[0].from)).await?;
        owner.refresh_quest_session(a.game_session_id, true).await;
        assert_eq!(
            use_at(
                owner,
                a,
                lever.selector.position.ok_or("lever")?,
                lever.selector.appearance.ok_or("graphic")?
            )
            .await?,
            UseDisposition::Committed,
            "{name}"
        );
        let actor = ritual_actor(owner, name).await?;
        super::super::questpc7_native_deaths_fixtures::lethal_creature(
            owner,
            a,
            actor,
            21100 + u64::try_from(ordinal)?,
            &format!("oteryn:creature.{name}"),
        )
        .await?;
        assert_eq!(
            value(
                owner,
                a,
                &format!("oteryn:quest-progress/quest/u12_20/grave_danger/graves/{site}")
            )
            .await?,
            2,
            "{site}"
        );
    }
    assert_eq!(value(owner, a, total).await?, 11);
    assert_eq!(value(owner, a, QUESTLINE).await?, 1);
    let last = callback(rows, "survey-6")?;
    let at = last.selector.position.ok_or("Kilmaresh")?;
    move_ritual_player(owner, a, go(Position { x: at.x + 1, ..at })).await?;
    let art = last.selector.appearance.ok_or("sarcophagus")?;
    assert_eq!(
        use_site_tool(owner, a, at, art, 31612).await?.0,
        UseDisposition::Committed
    );
    assert_ne!(
        use_site_tool(owner, a, at, art, 31612).await?.0,
        UseDisposition::Committed
    );
    assert_eq!(value(owner, a, total).await?, 12);
    assert_eq!(value(owner, a, QUESTLINE).await?, 2);
    assert_ne!(
        value(owner, a, oteryn_gameplay_quests::quest::grave_danger::DOOR).await?,
        1
    );
    access(owner, a).await?;
    owner.refresh_quest_session(a.game_session_id, true).await;
    let lever = callback(rows, "zelos-lever")?;
    let pad = lever
        .effects
        .encounter
        .as_ref()
        .ok_or("Zelos")?
        .players
        .iter()
        .find(|p| p.from.y == lever.selector.position.map_or(0, |p| p.y))
        .ok_or("pad")?;
    move_ritual_player(owner, a, go(pad.from)).await?;
    let king = drive_ritual(owner, a, h, rows, None).await?.ok_or("king")?;
    super::super::questpc7_native_deaths_fixtures::lethal_creature(
        owner,
        a,
        king,
        21200,
        "oteryn:creature.king_zelos",
    )
    .await?;
    assert_eq!(value(owner, a, QUESTLINE).await?, 4);
    step(
        owner,
        a,
        oteryn_protocol_oteryn::world_spatial::StepDirection::North,
    )
    .await?;
    report(owner, a, "report").await?;
    assert_eq!(value(owner, a, QUESTLINE).await?, 5);
    assert_eq!(value(owner, a, OUTFIT).await?, 1);
    let completion = "SELECT count(*) FROM game_character_quest_states s
        JOIN game_quest_reward_participants p USING(character_id, quest_key)
        WHERE s.quest_key=$1 AND p.committed_character_revision=s.completed_character_revision
        AND p.plan->'completes'='true'::jsonb";
    assert_eq!(
        sqlx::query_scalar::<_, i64>(completion)
            .bind(QUEST)
            .fetch_one(&h.pool)
            .await?,
        1
    );
    report(owner, a, "report").await?;
    assert_eq!(
        sqlx::query_scalar::<_, i64>(completion)
            .bind(QUEST)
            .fetch_one(&h.pool)
            .await?,
        1
    );
    let grants:i64=sqlx::query_scalar("SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key='oteryn:outfit.hand_of_the_inquisition/quest-grant/0'").fetch_one(&h.pool).await?;
    assert_eq!(grants, 1);
    super::cobra::exercise(owner, a, h, rows).await?;
    Ok(())
}

async fn use_site_tool(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    site: Position,
    appearance: u16,
    tool: u32,
) -> TestResult<(
    oteryn_protocol_oteryn::world_object::UseDisposition,
    Vec<u8>,
)> {
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseIntent, UseTarget, decode_use_intent, encode_item_use_intent,
    };
    tokio::time::sleep(crate::gameplay_transport::map_door::WORLD_USE_WITH_COOLDOWN).await;
    super::super::m44_source_lifecycle_fixtures::wait_for_world_action(owner, admitted).await?;
    let target = decode_use_intent(&super::super::questpc7_hoist_story_fixtures::target(
        owner, site, appearance,
    )?)
    .map_err(debug)?;
    let reference = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| {
            index.definition_ref(
                "Item",
                &format!("oteryn:item.tibia.i{tool}"),
                "definition-r1",
            )
        })
        .ok_or("site tool definition")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(target)),
        use_with_position: None,
    })
    .map_err(debug)?;
    let (next, disposition, actual) = super::super::rust_lottery_fixtures::exchange(
        owner,
        *admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(reference),
        None,
    )
    .await?;
    *admitted = next;
    Ok((disposition, actual))
}
pub(super) async fn access(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
) -> TestResult {
    use super::super::classic_quests_fixtures::{install, talk};
    use oteryn_gameplay_quests::quest::grave_danger::{DOOR, NPC};
    super::retire_jack(owner).await?;
    let [jack] = install(owner, a, [NPC]).await?;
    let next = a.continuity.next_command_id;
    for (offset, words) in ["hi", "report", "ultimate", "threat"]
        .into_iter()
        .enumerate()
    {
        assert_eq!(value(owner, a, QUESTLINE).await?, 2);
        assert_ne!(value(owner, a, DOOR).await?, 1);
        talk(owner, a, jack, next + u64::try_from(offset)?, words).await?;
    }
    assert_eq!(value(owner, a, QUESTLINE).await?, 3);
    assert_eq!(value(owner, a, DOOR).await?, 1);
    Ok(())
}
