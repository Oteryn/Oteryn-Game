//! Publish only five pinned Rotten Blood recipes under current native authority.
use super::*;
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LeverPartition {
    floor: i16,
    y: i32,
    first_x: i32,
    last_x: i32,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RottenActivities {
    sources: [(String, String, String); 5],
    bakragore_partitions: [LeverPartition; 2],
    creatures: std::collections::HashMap<String, String>,
}

// Invalid embedded data is a build defect. Never serve a partial catalogue.
#[allow(clippy::expect_used)]
static ROTTEN_ACTIVITIES: std::sync::LazyLock<RottenActivities> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/encounters/rotten-blood-activities.json"
    ))
    .expect("invalid embedded RottenActivities")
});

#[test]
fn loads_rotten_activities() {
    assert_eq!(
        ROTTEN_ACTIVITIES
            .sources
            .iter()
            .map(|row| row.0.as_str())
            .collect::<std::collections::BTreeSet<_>>(),
        ROTTEN_ACTIVITIES
            .creatures
            .keys()
            .map(String::as_str)
            .collect()
    );
    assert_eq!(
        ROTTEN_ACTIVITIES.sources.len(),
        ROTTEN_ACTIVITIES.creatures.len()
    );
    assert!(
        !ROTTEN_ACTIVITIES.creatures.is_empty()
            && ROTTEN_ACTIVITIES.creatures.values().all(|key| {
                oteryn_gameplay_quests::quest::rotten_blood::RottenBloodBoss::from_creature_key(key)
                    .is_some()
            })
    );
}

impl ActivityHandoffOwner {
    pub async fn activate_rotten_blood_boss_catalogue(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        active: &crate::content::ActiveGeneration,
        template: &crate::content::bosses::activity_template::QualifiedActivityRoomTemplate,
        world_origin: Option<(
            &crate::content::QualifiedNativeEntryRoom,
            &crate::foundation::ChannelContentPin,
        )>,
    ) -> Result<bool> {
        if !ROTTEN_ACTIVITIES.sources.iter().any(|(boss, path, sha)| {
            template.boss_key() == *boss
                && ROTTEN_ACTIVITIES
                    .creatures
                    .get(boss)
                    .is_some_and(|key| key == template.creature_key())
                && template.source_path() == *path
                && template.source_sha256() == *sha
        }) || template.issue_runtime_pin(active).is_err()
        {
            return Ok(false);
        }
        let RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } = fence.runtime_scope
        else {
            return Ok(false);
        };
        let recovery = authority
            .record_for(&self.root)
            .map_err(|_| DurabilityError::Unavailable)?;
        // Publication is append-only and checks exact policy equality on replay.
        // The following pass independently re-proves the Character, Node,
        // runtime and current activation before accepting this interpretation.
        if let Some((origin, pin)) = world_origin {
            self.publish_qualified_boss_rooms_from_world(
                node,
                std::slice::from_ref(template),
                active,
                origin,
                pin,
            )
            .await?;
        } else {
            self.publish_qualified_boss_rooms(node, std::slice::from_ref(template))
                .await?;
        }
        let root = self.root.clone();
        let node = node.clone();
        let fact = node.fact();
        let boss = template.boss_key().to_owned();
        let revision = template.content_revision().to_owned();
        let server = active.identity().server_artifact_digest();
        let client = active.identity().client_artifact_digest();
        let activation = active.activation_sequence();
        self.root.try_issue_semantic_pass()?.run(move|holder,deadline| {
            Box::pin(async move {
                let mut tx=begin_semantic_transaction(holder,deadline).await?;
                assert_recovery_fence(&mut tx,&recovery).await?;
                lock_admission_relations(&mut tx).await?;
                if retained_participant(&mut tx,&root,fence).await?.is_none()
                    || assert_item_only_fence(&mut tx,&fence,&node).await?.is_err() {return Ok(false);}
                let accepted:bool=sqlx::query_scalar("SELECT game_rotten_blood_boss_catalogue_activate($1,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4::text::numeric(20,0),encode($5,'hex')::uuid,$6::text::numeric(20,0),$7,$8::text::numeric(20,0),$9,$10,$11)")
                    .bind(boss).bind(world_id.as_bytes().as_slice()).bind(channel_id.as_bytes().as_slice()).bind(fence.scope_ownership_generation.get().to_string())
                    .bind(fact.node_id().as_bytes().as_slice()).bind(fact.registration_revision().to_string()).bind(node.sql_possession_secret())
                    .bind(activation.to_string()).bind(server.as_slice()).bind(client.as_slice()).bind(revision).fetch_one(&mut *tx).await?;
                commit_semantic_transaction(tx,deadline).await?;
                Ok(accepted)
            })
        }).await
    }
}

/// The shared admission owner already holds every current Character root/fence.
/// Reload actual Quest state in that transaction for the full resolved roster.
pub(super) async fn validate_entry(
    tx: &mut Transaction<'_, Postgres>,
    request: &ActivityEnterRequest,
    _now: i64,
    source_room: bool,
) -> Result<bool> {
    let Some(creature) = ROTTEN_ACTIVITIES
        .creatures
        .get(request.activity_key.as_str())
    else {
        return Ok(false);
    };
    let boss =
        oteryn_gameplay_quests::quest::rotten_blood::RottenBloodBoss::from_creature_key(creature)
            .ok_or(DurabilityError::InvalidStoredState)?;
    // Crystal rotten_bakragore.lua lever partitions are source cells; the
    // unpublished catalogue fallback admits at its own lever cells.
    if source_room
        && boss == oteryn_gameplay_quests::quest::rotten_blood::RottenBloodBoss::Bakragore
    {
        let mut selected = None;
        for participant in &request.participants {
            let p = participant.source_position.cell;
            let Some(partition) = ROTTEN_ACTIVITIES
                .bakragore_partitions
                .iter()
                .position(|row| {
                    p.floor == row.floor
                        && p.y == row.y
                        && (row.first_x..=row.last_x).contains(&p.x)
                })
            else {
                return Ok(false);
            };
            if selected.is_some_and(|before| before != partition) {
                return Ok(false);
            }
            selected = Some(partition);
        }
    }
    for participant in &request.participants {
        let character = participant.source.character_id;
        let level:Option<i64>=sqlx::query_scalar("SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid AND content_revision=$2 FOR SHARE")
            .bind(character.as_bytes().as_slice()).bind(&request.content_revision).fetch_optional(&mut **tx).await?;
        let Some(level) = level.and_then(|value| u32::try_from(value).ok()) else {
            return Ok(false);
        };
        let state = super::super::quest_state::rotten_blood::read_state(tx, character).await?;
        if boss != oteryn_gameplay_quests::quest::rotten_blood::RottenBloodBoss::Bakragore
            && !super::super::quest_state::rotten_charges::full(tx, character.as_bytes(), creature)
                .await?
        {
            return Ok(false);
        }
        if state.validate_entry(level, Some(boss)).is_err() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The same transaction has locked the complete roster and checked each
/// current lease and balance. Any unsuccessful successor rolls this back.
pub(super) async fn spend_charges(
    tx: &mut Transaction<'_, Postgres>,
    request: &ActivityEnterRequest,
) -> Result<()> {
    use oteryn_gameplay_quests::quest::rotten_blood::RottenBloodBoss;
    let Some(creature) = ROTTEN_ACTIVITIES.creatures.get(&request.activity_key) else {
        return Ok(());
    };
    if creature != RottenBloodBoss::Bakragore.creature_key() {
        for player in &request.participants {
            super::super::quest_state::rotten_charges::spend(
                tx,
                player.source.character_id.as_bytes(),
                creature,
            )
            .await?;
        }
    }
    Ok(())
}

pub(super) fn is_rotten(key: &str) -> bool {
    ROTTEN_ACTIVITIES.creatures.contains_key(key)
}
