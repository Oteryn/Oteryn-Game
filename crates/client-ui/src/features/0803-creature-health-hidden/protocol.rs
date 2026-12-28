//! What the client may show of a creature. Every name and health display reads it from here.
use oteryn_client_runtime::{WorldSpatialEntity, attack::EntityDetail};

/// The source hides this creature's name and health bar (entity field 17).
pub fn hidden(entity: &WorldSpatialEntity) -> bool {
    matches!(entity.detail, EntityDetail::ActorWithIcons { icons, .. } if icons.health_hidden())
}

/// The health percentage to show; `None` for a hidden creature and for anything but an actor.
pub fn health(entity: &WorldSpatialEntity) -> Option<u8> {
    match entity.detail {
        EntityDetail::Actor { health_percent, .. }
        | EntityDetail::ActorWithIcons { health_percent, .. } => {
            (!hidden(entity)).then_some(health_percent)
        }
        _ => None,
    }
}

/// The name to show: empty for a hidden creature (so no fallback applies), `None` when unknown.
pub fn name(entity: &WorldSpatialEntity) -> Option<&str> {
    if hidden(entity) {
        return Some("");
    }
    entity.display_name.as_ref()?.as_str().ok()
}

#[cfg(test)]
#[test]
fn a_hidden_creature_shows_neither_name_nor_health() {
    use oteryn_client_runtime::attack::{ActorPosition, EntityKind, StepDirection};
    let mut creature = WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: EntityKind::Creature,
        entity: oteryn_client_runtime::combat::EntityRef {
            identity: [9; 16],
            generation: 2,
        },
        position: ActorPosition {
            x: 1,
            y: 2,
            floor: 0,
        },
        detail: EntityDetail::ActorWithIcons {
            direction: StepDirection::North,
            appearance_ref: 1,
            health_percent: 100,
            icons: Default::default(),
        },
    };
    assert_eq!((health(&creature), name(&creature)), (Some(100), None));
    assert!(crate::battle::row_text(&creature).contains("100%"));
    if let EntityDetail::ActorWithIcons { icons, .. } = &mut creature.detail {
        *icons = icons.with_health_hidden();
    }
    assert!(hidden(&creature));
    assert_eq!((health(&creature), name(&creature)), (None, Some("")));
    assert!(!crate::battle::row_text(&creature).contains('%'));
}
