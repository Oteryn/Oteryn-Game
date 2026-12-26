//! Literal Rotten Blood source recipes through the shared native handoff owner.
use super::{ComposedFreshAdmission, connection::AdmittedSession};
use crate::content::bosses::activity_template::{
    PinnedActivitySourceRoom as Room, QualifiedActivityRoomTemplate,
};
use crate::durability::activity_handoff::{
    ActivityHandoffOwner, ActivityRefusal, boss_room::BossRoomDefinition,
};
use crate::foundation::MovementLocalPosition;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RottenBloodEntries {
    entries: Vec<Entry>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    boss: String,
    creature: String,
    #[serde(deserialize_with = "source_room")]
    room: Room,
    arrival: Option<[i32; 3]>,
    wave: Option<Wave>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Wave {
    pub(super) centre: [i32; 3],
    close: bool,
}

pub(super) fn source_room<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Room, D::Error> {
    let name: &str = serde::Deserialize::deserialize(de)?;
    Room::ALL
        .into_iter()
        .find(|room| room.name() == name)
        .ok_or_else(|| serde::de::Error::custom("unknown activity source room"))
}

// Invalid embedded content is a build defect. Refuse the entire catalogue.
#[allow(clippy::expect_used)]
static ROTTEN_BLOOD: std::sync::LazyLock<RottenBloodEntries> = std::sync::LazyLock::new(|| {
    let data: RottenBloodEntries = serde_json::from_str(include_str!(
        "../../../../../content/encounters/rotten-blood-entry.json"
    ))
    .expect("invalid embedded encounters/rotten-blood-entry.json");
    data
});

#[test]
fn rotten_blood_entries_load() {
    assert!(!ROTTEN_BLOOD.entries.is_empty());
    for row in &ROTTEN_BLOOD.entries {
        assert_eq!(source(&row.boss), Some(row.room));
        assert_eq!(is_rotten_blood(&row.creature), Some(row.boss.as_str()));
    }
}

fn entry(key: &str) -> Option<&'static Entry> {
    ROTTEN_BLOOD
        .entries
        .iter()
        .find(|row| row.boss == key || row.creature == key)
}

pub(super) fn wave(key: &str) -> Option<&'static Wave> {
    ROTTEN_BLOOD
        .entries
        .iter()
        .find(|row| row.creature == key)?
        .wave
        .as_ref()
}

pub(super) fn close_wave_creatures() -> impl Iterator<Item = &'static str> {
    ROTTEN_BLOOD
        .entries
        .iter()
        .filter(|row| row.wave.as_ref().is_some_and(|wave| wave.close))
        .map(|row| row.creature.as_str())
}

pub(super) fn is_rotten_blood(key: &str) -> Option<&'static str> {
    Some(&entry(key)?.boss)
}

fn source(key: &str) -> Option<Room> {
    Some(entry(key)?.room)
}
impl ComposedFreshAdmission<'_, '_, '_> {
    /// Whether the actor stands in this boss's authenticated source room, by
    /// the same proof `prepare_rotten_blood_catalogue` requires. Without it the
    /// lever stays on the generic endgame catalogue path.
    pub(super) async fn rotten_blood_source_qualified(&self, key: &str) -> bool {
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
    fn rotten_blood_template(
        &self,
        key: &str,
    ) -> Result<QualifiedActivityRoomTemplate, ActivityRefusal> {
        let entry = entry(key).ok_or(ActivityRefusal::ContentUnavailable)?;
        let kind = entry.room;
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
        if let Some([x, y, z]) = entry.arrival {
            let raw = crate::content::LogicalCell { x, y, z };
            let effective = crate::map::floor::resolve_teleport_arrival(room.movement_cells(), raw)
                .map_err(|_| ActivityRefusal::ContentUnavailable)?;
            match kind {
                Room::Vemiath => {
                    active.qualify_vemiath_activity_template(room, revision, effective)
                }
                Room::Ichgahal => {
                    active.qualify_ichgahal_activity_template(room, revision, effective)
                }
                _ => return Err(ActivityRefusal::ContentUnavailable),
            }
            .map_err(|_| ActivityRefusal::ContentUnavailable)
        } else {
            active
                .qualify_rotten_blood_activity_template(room, revision, kind)
                .map_err(|_| ActivityRefusal::ContentUnavailable)
        }
    }
    pub(super) async fn prepare_rotten_blood_catalogue(
        &self,
        admitted: AdmittedSession,
        key: &str,
        command_id: u64,
    ) -> Result<(), ActivityRefusal> {
        let template = self.rotten_blood_template(key)?;
        let active = self
            .active_generation
            .ok_or(ActivityRefusal::ContentUnavailable)?;
        let origin = self
            .effective_rooms()
            .gate_field_step_ingress()
            .ok_or(ActivityRefusal::ContentUnavailable)?;
        // Both accepted paths authenticate the real current map, never raw XYZ.
        let runtime = self.runtime.lock().await;
        let pin = runtime.content_pin();
        let start = pin.entry_start();
        // Clone is test-only; retain the exact immutable pin before releasing
        // its runtime owner for the durable publication below.
        let origin_pin = crate::foundation::ChannelContentPin::from_activation(
            pin.world_id(),
            pin.activation_sequence(),
            pin.server_artifact_digest(),
            pin.client_artifact_digest(),
            pin.frame_binding_digest(),
            pin.map_revision_digest(),
            (start.x, start.y, start.floor),
        );
        let world_origin = active.qualify_published_world_context(origin, &origin_pin);
        let qualified =
            origin.pinned_activity_source_room() == source(key) || world_origin.is_some();
        drop(runtime);
        if !qualified {
            return Err(ActivityRefusal::ContentUnavailable);
        }
        let fence = admitted
            .item_fence
            .ok_or(ActivityRefusal::AuthorityRejected)?;
        let owner = ActivityHandoffOwner::new(self.root.clone());
        if !super::AdmissionRetryBudget::for_command(self.root)
            .retry_preparation(async || {
                owner
                    .activate_rotten_blood_boss_catalogue(
                        self.character,
                        self.holder,
                        fence,
                        active,
                        &template,
                        world_origin.as_ref().map(|_| (origin, &origin_pin)),
                    )
                    .await
            })
            .await
            .map_err(|error| {
                super::operator_event(&format!(
                    "event=boss_activity_refused phase=rotten_blood_catalogue error={error:?} command_id={command_id}",
                ));
                if super::transient_preparation(&error) {
                    ActivityRefusal::Busy
                } else {
                    ActivityRefusal::AuthorityRejected
                }
            })?
        {
            return Err(ActivityRefusal::ContentChanged);
        }
        Ok(())
    }
    pub(super) async fn ensure_rotten_blood_definition_runtime(
        &self,
        definition: &BossRoomDefinition,
    ) -> Result<(), ActivityRefusal> {
        let template = self.rotten_blood_template(&definition.boss_key)?;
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
            || definition.policy.time_limit_ms != u64::from(template.time_limit_seconds()) * 1000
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
        .await?;
        Ok(())
    }
}
