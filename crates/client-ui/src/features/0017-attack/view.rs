use super::*;
pub fn row_text(entity: &WorldSpatialEntity) -> String {
    let health = crate::creature_health_hidden::health(entity)
        .map(|health| format!(" — {health}%"))
        .unwrap_or_default();
    let identity: String = entity
        .entity
        .identity
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!(
        "{:?} {}:{}{} ({}, {}, {})",
        entity.kind,
        identity,
        entity.entity.generation,
        health,
        entity.position.x,
        entity.position.y,
        entity.position.floor
    )
}
