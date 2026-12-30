use super::elvenbane_treasure_fixtures::{PREFIX, target};
use super::fixture::debug;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_quests::quest::{kill_objectives as rules, world_callbacks::Position};
use oteryn_protocol_oteryn::quest_log::{QuestLogQuery, QuestLogView};
use oteryn_protocol_oteryn::world_object::UseDisposition;

pub(super) async fn journal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    member: &AdmittedSession,
    phase: usize,
    defenders_done: usize,
) -> TestResult {
    let (_, line) =
        super::full_world_support::journey_quest_line(owner, member, rules::QUEST).await?;
    if phase == 0 {
        assert!(line.is_none());
        return Ok(());
    }
    let line = line.ok_or("Elvenbane quest line")?;
    assert_eq!(line.completed, phase == 4);
    let route = line.missions.first().ok_or("Elvenbane route mission")?;
    assert_eq!(route.name, "Elvenbane");
    assert!(
        route.text.contains(
            [
                "Find the entrance",
                "You entered the basement",
                "You crossed the poison chamber",
                "You defeated the dragon",
                "recovered all four treasures",
            ][phase]
        ),
        "unexpected Elvenbane route text: {}",
        route.text
    );
    assert_eq!(route.done, phase == 4);
    assert_eq!(
        line.missions[1..]
            .iter()
            .filter(|mission| mission.done)
            .count(),
        defenders_done,
    );
    Ok(())
}

pub(super) async fn relog_and_verify(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    member: &mut AdmittedSession,
    pool: &sqlx::PgPool,
) -> TestResult {
    let fence =
        super::full_world_support::reopen_journey_session(owner, member, pool, true).await?;
    // The successor actor needs its own saved cast state for poison field contact.
    super::quest_journey_runner_fixtures::durable_cast_state(owner, member).await?;
    let (index, _) =
        super::full_world_support::journey_quest_line(owner, member, rules::QUEST).await?;
    let QuestLogView::Line(line) = super::full_world_support::journey_log(
        owner,
        member,
        QuestLogQuery::Quest { quest_index: index },
    )
    .await?
    else {
        return Err("expected successor Elvenbane quest line".into());
    };
    assert_eq!(line.quest_index, index);
    assert!(line.completed);
    assert_eq!(line.missions.len(), 5);
    assert!(line.missions.iter().all(|mission| mission.done));
    assert!(line.missions[0].text.contains("returned from the fortress"));
    let state = owner
        .root
        .read_character_quest_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    assert_eq!(state.tracks().get(rules::PHASE), Some(&4));
    assert!(
        state
            .states()
            .get(rules::QUEST)
            .is_some_and(|state| state.completed)
    );

    rewards(owner, member, pool, fence.character_id.as_bytes()).await?;
    super::elvenbane_treasure_fixtures::return_to_chests(owner, member).await?;
    for (x, y, approach_x, approach_y) in [
        (32588, 31645, 32589, 31645),
        (32588, 31644, 32589, 31644),
        (32591, 31647, 32591, 31646),
        (32590, 31647, 32590, 31646),
    ] {
        super::desert_earned_route_fixtures::walk_to(
            owner,
            member,
            Position {
                x: approach_x,
                y: approach_y,
                floor: -3,
            },
        )
        .await?;
        let chest = target(owner, x, y)?;
        assert_eq!(
            super::annihilator_route_fixtures::use_target(owner, member, &chest).await?,
            UseDisposition::NothingToUse,
            "source chest at ({x}, {y}) was consumed under the previous lease",
        );
    }
    rewards(owner, member, pool, fence.character_id.as_bytes()).await?;
    journal(owner, member, 4, 4).await?;
    eprintln!("POSTGRES_CASE_COMPLETED elvenbane_full_journey");
    Ok(())
}

async fn rewards(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    member: &AdmittedSession,
    pool: &sqlx::PgPool,
    character: &[u8; 16],
) -> TestResult {
    let map = owner.bundle_map().ok_or("Elvenbane source map")?;
    let report = crate::content::world_reward_claims::bind_embedded_reward_claims(
        map.overlay.base().as_ref(),
        &|_| true,
    )?;
    let mut expected_claims = Vec::new();
    let mut expected_children = Vec::new();
    let mut expected_roots = Vec::new();
    for (suffix, root_id) in [
        ("bp1", 2853),
        ("bp2", 2853),
        ("dwarven_shield", 3425),
        ("morning_star", 3282),
    ] {
        let key = format!("{PREFIX}{suffix}");
        let claim = report
            .served
            .iter()
            .find(|claim| claim.key.as_str() == key)
            .ok_or("served Elvenbane source claim")?;
        let [placement] = claim.placements.as_slice() else {
            return Err("expected one source placement per Elvenbane reward".into());
        };
        expected_children.extend(placement.contents.iter().map(|child| {
            (
                key.clone(),
                child.item.key().as_str().to_owned(),
                i64::from(child.count),
            )
        }));
        expected_roots.push((key.clone(), format!("oteryn:item.tibia.i{root_id}"), 1_i64));
        expected_claims.push(key);
    }
    expected_children.sort();
    let claims: Vec<String> = sqlx::query_scalar(
        "SELECT claim_production_key FROM game_reward_claims WHERE character_id = encode($1,'hex')::uuid
         ORDER BY claim_production_key",
    ).bind(character.as_slice()).fetch_all(pool).await?;
    assert_eq!(claims, expected_claims);
    let roots: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT m.claim_production_key, i.definition_production_key, i.quantity::bigint
         FROM game_reward_claim_mint_receipts m
         JOIN game_item_instances i USING (item_instance_id)
         JOIN game_item_container_entries e USING (item_instance_id, character_id)
         WHERE m.character_id = encode($1,'hex')::uuid ORDER BY m.claim_production_key",
    )
    .bind(character.as_slice())
    .fetch_all(pool)
    .await?;
    assert_eq!(roots, expected_roots);
    let children: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT m.claim_production_key, i.definition_production_key, i.quantity::bigint
         FROM game_reward_claim_mint_receipts m
         JOIN game_item_nested_entries e ON e.parent_item_instance_id = m.item_instance_id
         JOIN game_item_instances i ON i.item_instance_id = e.item_instance_id
         WHERE m.character_id = encode($1,'hex')::uuid
         ORDER BY m.claim_production_key, i.definition_production_key, i.quantity",
    )
    .bind(character.as_slice())
    .fetch_all(pool)
    .await?;
    assert_eq!(children, expected_children);

    // Admission's item fence must own the same reward custody as the durable session.
    let fence = member.item_fence.ok_or("successor item fence")?;
    assert_eq!(fence.character_id.as_bytes(), character);
    Ok(())
}
