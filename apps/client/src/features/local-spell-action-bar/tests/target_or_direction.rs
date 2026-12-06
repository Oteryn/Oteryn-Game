use super::*;

#[test]
fn spell_cursor_aim_uses_negotiated_target_or_direction() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::combat_input::{CombatCommand, PlayCommand};
    use crate::play::{BarAction, SpellAim};
    use oteryn_client_runtime::world_interaction::{Selection, Target};
    use oteryn_session::{
        ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, WorldSpatialEntity,
        spell_catalog::*,
    };

    let (link, mut commands, outbox) = play_channel();
    let mut view = view()?;
    outbox.hotkey_own_actor(Some(WorldSpatialEntity {
        motion: None,
        entity: EntityRef {
            identity: [1; 16],
            generation: 1,
        },
        display_name: None,
        kind: EntityKind::Player,
        position: ActorPosition {
            x: 100,
            y: 100,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    }));
    let position = ActorPosition {
        x: 101,
        y: 100,
        floor: 7,
    };
    crate::play::mailbox::lock(&link.mailbox).bar_actions.cursor = Some((
        Target::Position(position),
        Selection {
            position,
            binding: None,
        },
    ));
    for (words, flag, expect_cursor) in [
        ("exori flam", None, true),
        ("exori flam", Some(false), false),
        ("exura", Some(true), true),
    ] {
        let entry = SpellCatalogEntry {
            cast_index: 1,
            name: "Test spell".into(),
            words: words.into(),
            level: 1,
            mana: 1,
            mana_percent: false,
            soul: 0,
            learned: true,
            available: true,
            cooldown_groups: vec![],
            rune_item: None,
            needs_direction: None,
            target_or_direction: flag,
        };
        let payload = encode_catalog_for_session(&[entry], false, flag.is_some())
            .map_err(|e| format!("{e:?}"))?;
        outbox.spell_catalog_initialize_for_session(true, false, flag.is_some(), Some(payload))?;
        assert!(link.assign_bar_action(
            0,
            BarAction::Spell {
                name: "Test spell".into(),
                words: words.into(),
                aim: SpellAim::Cursor,
            }
        ));
        assert!(link.bar_gesture(crate::play::BarGesture::Aim {
            slot: 0,
            aim: SpellAim::Cursor
        }));
        view.cast(std::num::NonZeroU32::MIN);
        view.tick(&link).map_err(|_| "tick")?;
        let command = commands.try_recv()?;
        if expect_cursor {
            assert!(matches!(
                command,
                PlayCommand::Combat(CombatCommand::CastCursor { .. })
            ));
        } else {
            assert!(matches!(
                command,
                PlayCommand::Combat(CombatCommand::CastFacing { .. })
            ));
        }
    }
    Ok(())
}
