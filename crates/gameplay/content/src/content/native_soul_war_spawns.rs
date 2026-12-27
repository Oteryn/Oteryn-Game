//! Exact bounded XML DATA. The physical Spawner remains the timer/actor owner.
use super::project::native_spell_world::PinnedActivitySourceRoom;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::content) struct AmbientXmlSpawn {
    pub position: [i32; 3],
    pub radius: u16,
    pub respawn_seconds: u64,
    pub creature_key: String,
    pub source_path: String,
    pub source_sha256: String,
    pub line: u64,
}

pub(in crate::content) fn expected(room: PinnedActivitySourceRoom) -> Option<serde_json::Value> {
    let group = AMBIENT_SPAWNS.as_ref().ok()?.rooms.get(room.name())?;
    let capture: Vec<serde_json::Value> = serde_json::from_slice(include_bytes!(
        "../../../../../tools/content-schema/native-gameplay/srx3-spite-spawns.json"
    ))
    .ok()?;
    let rows: Vec<_> = capture
        .into_iter()
        .filter(|row| {
            row.get("creature_key")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|key| group.keys.iter().any(|candidate| candidate == key))
        })
        .collect();
    if rows.len() != group.count {
        return None;
    }
    for row in &rows {
        let typed: AmbientXmlSpawn = serde_json::from_value(row.clone()).ok()?;
        if typed.radius != 1
            || typed.line == 0
            || typed.source_path != "data-global/world/world-monster.xml"
            || typed.source_sha256
                != "f90e82203a112c9068d4ed123e3e5bb4c1b9743f2c2d3bcb12039ac8ebd9ad4e"
            || typed.respawn_seconds != group.respawn_seconds
        {
            return None;
        }
    }
    Some(serde_json::Value::Array(rows))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnGroup {
    keys: Vec<String>,
    count: usize,
    respawn_seconds: u64,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AmbientSpawns {
    rooms: std::collections::BTreeMap<String, SpawnGroup>,
}

static AMBIENT_SPAWNS: std::sync::LazyLock<Result<AmbientSpawns, serde_json::Error>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/encounters/ambient-spawns.json"
        ))
    });

#[test]
fn ambient_spawns_loads() -> Result<(), &'static serde_json::Error> {
    let data = AMBIENT_SPAWNS.as_ref()?;
    assert!(!data.rooms.is_empty());
    assert!(
        data.rooms
            .values()
            .all(|group| group.count >= group.keys.len() && group.respawn_seconds > 0)
    );
    Ok(())
}
