//! Literal Soul War source recipes through the shared native handoff owner.
use super::{ComposedFreshAdmission, connection::AdmittedSession};
use crate::content::bosses::activity_template::{
    PinnedActivitySourceRoom as Room, QualifiedActivityRoomTemplate,
};
use crate::durability::DurabilityError;
use crate::durability::activity_handoff::{
    ActivityHandoffOwner, ActivityRefusal, boss_room::BossRoomDefinition,
};
use crate::foundation::{ChannelContentPin, MovementLocalPosition};

pub(super) enum SoulWarCatalogueError {
    Refused(ActivityRefusal),
    Outstanding,
}

impl From<ActivityRefusal> for SoulWarCatalogueError {
    fn from(reason: ActivityRefusal) -> Self {
        Self::Refused(reason)
    }
}

pub(super) use oteryn_protocol_oteryn::boss_encounter::soul_war_room_key as is_soul_war;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SoulWarEntries {
    entries: Vec<Entry>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    boss: String,
    #[serde(deserialize_with = "super::rotten_blood_entry::source_room")]
    room: Room,
}

// Invalid embedded content is a build defect. Refuse the entire catalogue.
#[allow(clippy::expect_used)]
static SOUL_WAR: std::sync::LazyLock<SoulWarEntries> = std::sync::LazyLock::new(|| {
    let data: SoulWarEntries = serde_json::from_str(include_str!(
        "../../../../../content/encounters/soul-war-entry.json"
    ))
    .expect("invalid embedded encounters/soul-war-entry.json");
    data
});

#[test]
fn soul_war_entries_load() {
    assert!(!SOUL_WAR.entries.is_empty());
    for row in &SOUL_WAR.entries {
        assert_eq!(source(&row.boss), Some(row.room));
    }
}

fn source(key: &str) -> Option<Room> {
    let boss = is_soul_war(key)?;
    Some(SOUL_WAR.entries.iter().find(|row| row.boss == boss)?.room)
}
impl ComposedFreshAdmission<'_, '_, '_> {
    /// Whether the actor stands in this boss's authenticated source room, by
    /// the same proof `prepare_soul_war_catalogue` requires. Without it the
    /// lever stays on the generic endgame catalogue path.
    pub(super) async fn soul_war_source_qualified(&self, key: &str) -> bool {
        let (Some(active), Some(origin)) = (
            self.active_generation,
            self.effective_rooms().gate_field_step_ingress(),
        ) else {
            return false;
        };
        let runtime = self.runtime.lock().await;
        origin.pinned_activity_source_room() == source(key)
            || active
                .qualify_published_world_context(origin, runtime.content_pin())
                .is_some()
    }
    fn soul_war_template(
        &self,
        key: &str,
    ) -> Result<QualifiedActivityRoomTemplate, ActivityRefusal> {
        let kind = source(key).ok_or(ActivityRefusal::ContentUnavailable)?;
        let active = self
            .active_generation
            .ok_or(ActivityRefusal::ContentUnavailable)?;
        let room = self
            .activity_runtimes
            .source_room(kind)
            .ok_or(ActivityRefusal::ContentUnavailable)?;
        let revision = active
            .native_gameplay()
            .and_then(|n| n.training_formula())
            .map(|f| f.content_revision())
            .ok_or(ActivityRefusal::ContentUnavailable)?;
        active
            .qualify_soul_war_activity_template(room, revision, kind)
            .map_err(|_error| {
                #[cfg(test)]
                eprintln!("PR3056_SOUL_WAR_ENTRY stage=qualified_template refusal={_error:?}");
                ActivityRefusal::ContentUnavailable
            })
    }
    pub(super) async fn prepare_soul_war_catalogue(
        &self,
        admitted: AdmittedSession,
        key: &str,
    ) -> Result<(), SoulWarCatalogueError> {
        let template = self.soul_war_template(key)?;
        let active = self
            .active_generation
            .ok_or(ActivityRefusal::ContentUnavailable)?;
        let origin = self
            .effective_rooms()
            .gate_field_step_ingress()
            .ok_or(ActivityRefusal::ContentUnavailable)?;
        // Bind the publication to the carrier's map. The private template
        // still supplies the destination and its separate runtime pin.
        let origin_pin = {
            let runtime = self.runtime.lock().await;
            let pin = runtime.content_pin();
            let start = pin.entry_start();
            ChannelContentPin::from_activation(
                pin.world_id(),
                pin.activation_sequence(),
                pin.server_artifact_digest(),
                pin.client_artifact_digest(),
                pin.frame_binding_digest(),
                pin.map_revision_digest(),
                (start.x, start.y, start.floor),
            )
        };
        let world_origin = active.qualify_published_world_context(origin, &origin_pin);
        let qualified =
            origin.pinned_activity_source_room() == source(key) || world_origin.is_some();
        if !qualified {
            return Err(ActivityRefusal::ContentUnavailable.into());
        }
        let fence = admitted
            .item_fence
            .ok_or(ActivityRefusal::AuthorityRejected)
            .inspect_err(|_| {
                #[cfg(test)]
                eprintln!("PR3056_SOUL_WAR_ENTRY stage=source_fence refusal=AuthorityRejected");
            })?;
        if !ActivityHandoffOwner::new(self.root.clone())
            .activate_soul_war_boss_catalogue(
                self.character,
                self.holder,
                fence,
                active,
                &template,
                world_origin.as_ref().map(|_| (origin, &origin_pin)),
            )
            .await
            .map_err(|error| {
                #[cfg(test)]
                eprintln!("PR3056_SOUL_WAR_ENTRY stage=catalogue_activation error={error:?}");
                match error {
                    DurabilityError::Unavailable | DurabilityError::SessionUseAuthorization(_) => {
                        ActivityRefusal::AuthorityRejected.into()
                    }
                    // Publication and activation can both lose their COMMIT response.
                    // Only a definite refusal can be written as a terminal result.
                    _ => SoulWarCatalogueError::Outstanding,
                }
            })?
        {
            #[cfg(test)]
            eprintln!("PR3056_SOUL_WAR_ENTRY stage=catalogue_activation refusal=ContentChanged");
            return Err(ActivityRefusal::ContentChanged.into());
        }
        Ok(())
    }
    pub(super) async fn ensure_soul_war_definition_runtime(
        &self,
        definition: &BossRoomDefinition,
    ) -> Result<(), ActivityRefusal> {
        let template = self.soul_war_template(&definition.boss_key)?;
        let cell = |p: crate::content::LogicalCell| {
            crate::durability::character_last_position::LastPositionCell {
                x: p.x,
                y: p.y,
                floor: p.z as i16,
            }
        };
        if definition.boss_key != template.boss_key()
            || definition.boss_creature_key != template.creature_key()
            || definition.content_revision != template.content_revision()
            || definition.room_template_key != template.template_key()
            || definition.template_revision != template.template_revision()
            || definition.policy.minimum_players != 1
            || definition.policy.maximum_players != 5
            || definition.policy.minimum_level != 250
            || definition.policy.cooldown_ms != u64::from(template.cooldown_seconds()) * 1000
            || definition.policy.time_limit_ms != 1_200_000
            || definition.after_kill_ms != 60_000
            || definition.lever_positions
                != template
                    .lever_positions()
                    .iter()
                    .copied()
                    .map(cell)
                    .collect::<Vec<_>>()
            || definition.entry_positions
                != template
                    .entry_positions()
                    .iter()
                    .copied()
                    .map(cell)
                    .collect::<Vec<_>>()
            || definition.boss_position != cell(template.boss_position())
            || definition.exit_position != cell(template.exit_position())
        {
            #[cfg(test)]
            eprintln!("PR3056_SOUL_WAR_ENTRY stage=definition_policy refusal=ContentChanged");
            return Err(ActivityRefusal::ContentChanged);
        }
        let boss = definition.boss_position;
        self.ensure_pinned_source_runtime(
            source(&definition.boss_key).ok_or(ActivityRefusal::ContentUnavailable)?,
            Some((
                template.creature_key(),
                MovementLocalPosition {
                    x: boss.x,
                    y: boss.y,
                    floor: boss.floor,
                },
            )),
            1024,
        )
        .await
        .inspect_err(|_error| {
            #[cfg(test)]
            eprintln!("PR3056_SOUL_WAR_ENTRY stage=pinned_runtime refusal={_error:?}");
        })?;
        Ok(())
    }
}
