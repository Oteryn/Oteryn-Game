//! Crystal actions_outburst_lever.lua1–41 and BossLever defaults64–70.
use super::*;
impl ActiveGeneration {
    pub fn qualify_outburst_activity_template(
        &self,
        room: &QualifiedNativeEntryRoom,
        content_revision: &str,
    ) -> Result<QualifiedActivityRoomTemplate, ActivityTemplateRefusal> {
        use ActivityTemplateRefusal as R;
        if room.pinned_activity_source_room() != Some(PinnedActivitySourceRoom::CallbackOutburst)
            || room.compiled().server_digest() != self.identity().server_artifact_digest()
            || room.compiled().client_digest() != self.identity().client_artifact_digest()
            || content_revision.is_empty()
            || content_revision.len() > 128
        {
            return Err(R::SourceMapUnavailable);
        }
        let data = OUTBURST_ROOM
            .as_ref()
            .map_err(|_| R::SourceMapUnavailable)?;
        let native = self
            .native_gameplay()
            .ok_or(R::CreatureClosureUnavailable)?;
        let record = native
            .creature_profiles()
            .records
            .iter()
            .find(|r| r.profile.target.key == data.creature_key)
            .ok_or(R::CreatureClosureUnavailable)?;
        let rewards = native
            .reward_table()
            .row(&data.creature_key)
            .map_err(|_| R::CreatureClosureUnavailable)?;
        qualify_instance_death_descendant(&record.profile.data, &rewards)?;
        let cell = |[x, y, z]: [i32; 3]| LogicalCell { x, y, z };
        let levers = data.levers.iter().copied().map(cell).collect::<Vec<_>>();
        let entries = vec![cell(data.entry); data.entry_count];
        let boss = cell(data.boss);
        let exit = cell(data.exit);
        for at in levers
            .iter()
            .chain(entries.iter())
            .copied()
            .chain([boss, exit])
        {
            if room
                .movement_cells()
                .index()
                .lookup(room.movement_cells().scope(), at)
                .ok()
                != Some(crate::content::CollisionClass::Walkable)
            {
                return Err(R::UnknownPlacement);
            }
        }
        Ok(QualifiedActivityRoomTemplate {
            protected_positions: Vec::new(),
            spite_source_setup: None,
            boss_forms: None,
            boss_key: data.boss_key.clone(),
            template_key: data.template_key.clone(),
            template_revision: "crystal-201189f".into(),
            content_revision: content_revision.into(),
            creature_key: data.creature_key.clone(),
            source_path:
                "data-global/scripts/quests/heart_of_destruction/actions_outburst_lever.lua".into(),
            source_sha256: "89acba0c46b779140af5fcff854f9e9c37bec19af05937c8112de219fcc454f7"
                .into(),
            room: room.clone(),
            source_levers: levers,
            entries,
            boss_position: boss,
            source_exit_position: exit,
            exit_position: exit,
            exit_teleporter: None,
            minimum_players: data.minimum_players,
            minimum_level: data.minimum_level,
            cooldown_seconds: data.cooldown_seconds,
            time_limit_seconds: data.time_limit_seconds,
            after_kill_seconds: data.after_kill_seconds,
            activation_sequence: self.activation_sequence(),
            server_digest: self.identity().server_artifact_digest(),
            client_digest: self.identity().client_artifact_digest(),
            activation_frame_binding_digest: room.frame_binding().digest(),
        })
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct OutburstRoom {
    levers: Vec<[i32; 3]>,
    entry: [i32; 3],
    entry_count: usize,
    boss: [i32; 3],
    exit: [i32; 3],
    boss_key: String,
    template_key: String,
    creature_key: String,
    minimum_players: u32,
    minimum_level: u32,
    cooldown_seconds: u32,
    time_limit_seconds: u32,
    after_kill_seconds: u32,
}

static OUTBURST_ROOM: std::sync::LazyLock<Result<OutburstRoom, serde_json::Error>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../../content/encounters/callback-outburst/activity.json"
        ))
    });

#[test]
fn outburst_room_loads() -> Result<(), &'static serde_json::Error> {
    let data = OUTBURST_ROOM.as_ref()?;
    assert_eq!(data.levers.len(), data.entry_count);
    assert!(data.minimum_players > 0 && data.time_limit_seconds > 0);
    Ok(())
}
