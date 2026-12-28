//! Literal Rotten Blood source recipes through the shared native handoff owner.

use crate::content::bosses::activity_template::PinnedActivitySourceRoom as Room;
use crate::content::bosses::activity_template::QualifiedActivityRoomTemplate;
use crate::durability::activity_handoff::boss_room::BossRoomDefinition;
use crate::durability::activity_handoff::{ActivityHandoffOwner, ActivityRefusal};
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RottenEntry {
    pub boss: String,
    pub creature: String,
    pub room: SourceRoom,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntryRooms {
    pub rotten_blood: Vec<RottenEntry>,
    pub soul_war: std::collections::HashMap<String, SourceRoom>,
}

pub struct SourceRoom(pub Room);

impl<'de> serde::Deserialize<'de> for SourceRoom {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        Room::ALL
            .into_iter()
            .find(|room| room.name() == name)
            .map(Self)
            .ok_or_else(|| serde::de::Error::custom("unknown activity source room"))
    }
}

// Malformed embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static ENTRY_ROOMS: std::sync::LazyLock<EntryRooms> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/boss-entry-rooms.json"
    ))
    .expect("invalid embedded boss-entry-rooms")
});

#[test]
pub fn entry_rooms_loads() {
    assert!(
        ENTRY_ROOMS
            .rotten_blood
            .iter()
            .all(
                |entry| is_rotten_blood(&entry.creature) == Some(entry.boss.as_str())
                    && source(&entry.boss).is_some()
            )
            && ENTRY_ROOMS
                .soul_war
                .keys()
                .all(|key| soul_war_source(key).is_some())
    );
}

pub fn entry(key: &str) -> Option<&'static RottenEntry> {
    ENTRY_ROOMS
        .rotten_blood
        .iter()
        .find(|row| row.boss == key || row.creature == key)
}

pub fn is_rotten_blood(key: &str) -> Option<&'static str> {
    Some(&entry(key)?.boss)
}

pub fn source(key: &str) -> Option<Room> {
    Some(entry(key)?.room.0)
}

pub fn soul_war_source(boss: &str) -> Option<Room> {
    Some(ENTRY_ROOMS.soul_war.get(boss)?.0)
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Whether the actor stands in this boss's authenticated source room, by
    /// the same proof `prepare_rotten_blood_catalogue` requires. Without it the
    /// lever stays on the generic endgame catalogue path.
    pub async fn rotten_blood_source_qualified(&self, key: &str) -> bool {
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

    pub async fn prepare_rotten_blood_catalogue(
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
        if !oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(self.root)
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
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                    "event=boss_activity_refused phase=rotten_blood_catalogue error={error:?} command_id={command_id}",
                ));
                if oteryn_gameplay_dispatch_core::gameplay_transport::transient_preparation(&error) {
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

    pub async fn ensure_rotten_blood_definition_runtime(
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
        self.host
            .ensure_pinned_source_runtime(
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

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub fn rotten_blood_template(
        &self,
        key: &str,
    ) -> Result<QualifiedActivityRoomTemplate, ActivityRefusal> {
        let kind = source(key).ok_or(ActivityRefusal::ContentUnavailable)?;
        let active = self
            .active_generation
            .ok_or(ActivityRefusal::ContentUnavailable)?;
        let room = self
            .host
            .activity_source_room(kind)
            .ok_or(ActivityRefusal::ContentUnavailable)?;
        let revision = active
            .native_gameplay()
            .and_then(|n| n.training_formula())
            .map(|f| f.content_revision())
            .ok_or(ActivityRefusal::ContentUnavailable)?;
        if matches!(kind, Room::Vemiath | Room::Ichgahal) {
            let [x, y, z] = kind
                .rotten_exit_arrival()
                .ok_or(ActivityRefusal::ContentUnavailable)?;
            let raw = crate::content::LogicalCell { x, y, z };
            let effective = crate::map::floor::resolve_teleport_arrival(room.movement_cells(), raw)
                .map_err(|_| ActivityRefusal::ContentUnavailable)?;
            if kind == Room::Vemiath {
                active.qualify_vemiath_activity_template(room, revision, effective)
            } else {
                active.qualify_ichgahal_activity_template(room, revision, effective)
            }
            .map_err(|_| ActivityRefusal::ContentUnavailable)
        } else {
            active
                .qualify_rotten_blood_activity_template(room, revision, kind)
                .map_err(|_| ActivityRefusal::ContentUnavailable)
        }
    }
}
