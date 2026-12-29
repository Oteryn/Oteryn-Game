//! Read-only progress prerequisites for world portals. The caller has proved
//! the active character session, callback placement and reset epoch.
use super::*;

// Fandom The Mage's Tower World Change/Spoiler (1095409), Requirements.
// The New Frontier's supplies-report ends mission 2 before settlement access.
oteryn_gameplay_domain::content_profile!(
    include_str!("../../../../../../../../content/encounters/world-changes/portal-access.json"),
    callback: Key,
    quest: Key,
    track: Key,
    minimum: i64,
);

pub(super) async fn permitted(
    tx: &mut Transaction<'_, Postgres>,
    character: crate::domain::CharacterId,
    callback: &str,
) -> Result<bool, DurabilityError> {
    if callback != PROFILE.callback {
        return Ok(true);
    }
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_quest_tracks
         WHERE character_id=encode($1,'hex')::uuid AND track_key=$2 AND quest_key=$3 AND value >= $4)",
    )
    .bind(character.as_bytes().as_slice())
    .bind(PROFILE.track)
    .bind(PROFILE.quest)
    .bind(PROFILE.minimum)
    .fetch_one(&mut **tx)
    .await?)
}

#[test]
fn portal_access_matches_the_supplies_report() -> Result<(), Box<dyn std::error::Error>> {
    let bindings: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../../../content/quests/authored-bindings/the-new-frontier.json"
    ))?;
    let quest = &bindings["quests"][0];
    assert_eq!(quest["quest"], PROFILE.quest);
    let report = quest["stages"]
        .as_array()
        .ok_or("stages")?
        .iter()
        .find(|stage| stage["key"] == "supplies-report")
        .ok_or("supplies report")?;
    let storage = report["trigger"]["callback"]["storage"]
        .as_array()
        .ok_or("storage")?;
    assert!(storage.iter().any(|effect| {
        effect["track"] == PROFILE.track
            && effect["set"] == PROFILE.minimum
            && effect["maximum"]
                .as_i64()
                .is_some_and(|before| before < PROFILE.minimum)
    }));
    assert!(world_change_requirement(PROFILE.callback).is_some());
    Ok(())
}
