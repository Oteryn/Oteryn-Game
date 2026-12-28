//! Which attack Secure Mode ends. The mode only protects unmarked characters, so a monster or a
//! marked character stays the target.
use oteryn_client_runtime::party_skull::PartyIcon;
use oteryn_client_ui::battle::BattlePanel;
use oteryn_session::{EntityKind, EntityRef};

/// `PartyIcon::skull` values that do not mark a character for the server: none and green.
const UNMARKED: [u8; 2] = [0, 2];

/// The current target when it is a character that Secure Mode forbids to attack.
pub(super) fn forbidden_target(panel: &BattlePanel, icons: &[PartyIcon]) -> Option<EntityRef> {
    let target = panel.combat?.target?;
    let player = panel
        .visible_actors
        .iter()
        .chain(&panel.rows)
        .any(|row| row.entity == target && row.kind == EntityKind::Player);
    let marked = icons
        .iter()
        .any(|icon| icon.entity == target && !UNMARKED.contains(&icon.skull));
    (player && !marked).then_some(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_session::{
        ActorCombatState, ActorPosition, ChaseMode, EntityDetail, FightMode, FightModes,
        StepDirection, WorldSpatialEntity,
    };

    #[test]
    fn secure_mode_only_ends_an_attack_on_an_unmarked_character() {
        let entity = EntityRef {
            identity: [2; 16],
            generation: 1,
        };
        let panel = |kind| BattlePanel {
            visible_actors: vec![WorldSpatialEntity {
                motion: None,
                display_name: None,
                kind,
                entity,
                position: ActorPosition {
                    x: 101,
                    y: 100,
                    floor: 7,
                },
                detail: EntityDetail::Actor {
                    direction: StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            }],
            combat: Some(ActorCombatState {
                target: Some(entity),
                modes: FightModes {
                    fight_mode: FightMode::Balanced,
                    chase: ChaseMode::Stand,
                    secure: false,
                },
                in_fight: true,
            }),
            ..BattlePanel::default()
        };
        let skull = |skull| {
            [PartyIcon {
                entity,
                shield: 0,
                skull,
            }]
        };
        assert_eq!(forbidden_target(&panel(EntityKind::Creature), &[]), None);
        let player = panel(EntityKind::Player);
        assert_eq!(forbidden_target(&player, &[]), Some(entity));
        assert_eq!(forbidden_target(&player, &skull(0)), Some(entity));
        assert_eq!(forbidden_target(&player, &skull(2)), Some(entity));
        assert_eq!(forbidden_target(&player, &skull(3)), None);
    }
}
