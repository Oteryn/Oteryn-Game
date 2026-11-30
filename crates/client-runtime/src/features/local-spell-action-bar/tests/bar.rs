use super::*;
#[test]
fn bindings_keep_cast_indices_and_project_spell_and_group_cooldowns() -> Result<(), &'static str> {
    let mut bar = ActionBar::default();
    let slot = NonZeroU32::new(1).ok_or("slot")?;
    let spell = NonZeroU32::new(71).ok_or("spell")?;
    assert!(bar.bind(0, Some(spell)));
    assert_eq!(bar.spell(slot), Some(spell));
    assert!(bar.bind(11, Some(spell)));
    assert!(!bar.bind(ACTION_BAR_SLOTS, Some(spell)));
    assert!(!bar.bind(0, NonZeroU32::new(1 << 28)));
    use oteryn_session::{ActorCooldownKind, ActorCooldowns};
    let state = ActorCooldowns {
        server_now_ms: 100,
        rtt_ms: None,
        entries: vec![
            oteryn_session::ActorCooldown {
                kind: ActorCooldownKind::Spell,
                id: 71,
                expires_at_ms: 120,
            },
            oteryn_session::ActorCooldown {
                kind: ActorCooldownKind::Group,
                id: 2,
                expires_at_ms: 150,
            },
        ],
    };
    assert_eq!(state.entries[0].kind, ActorCooldownKind::Spell);
    let received_at = Instant::now();
    bar.apply_cooldowns(&ActorCooldownUpdate {
        value: state,
        received_at,
        snapshot: true,
    });
    assert_eq!(bar.remaining_ms_at(spell, &[], received_at), 20);
    assert_eq!(bar.remaining_ms_at(spell, &[2], received_at), 50);
    assert!(bar.bind(0, None));
    assert_eq!(bar.spell(slot), None);
    Ok(())
}

#[test]
fn snapshot_after_sparse_update_keeps_cooldown_progress() {
    use std::time::Duration;

    let mut bar = ActionBar::default();
    let started_at = Instant::now();
    let update = |received_at, snapshot, server_now_ms, expires_at_ms| ActorCooldownUpdate {
        value: ActorCooldowns {
            server_now_ms,
            rtt_ms: None,
            entries: vec![oteryn_session::ActorCooldown {
                kind: ActorCooldownKind::Spell,
                id: 71,
                expires_at_ms,
            }],
        },
        received_at,
        snapshot,
    };
    bar.apply_cooldowns(&update(started_at, false, 0, 8_000));
    let halfway = started_at + Duration::from_secs(4);
    assert_eq!(bar.cooldown_at(false, 71, halfway), (4_000, 8_000));

    bar.apply_cooldowns(&update(halfway, true, 104_000, 108_000));
    assert_eq!(bar.cooldown_at(false, 71, halfway), (4_000, 8_000));

    let later = halfway + Duration::from_secs(1);
    bar.apply_cooldowns(&update(later, true, 105_000, 108_000));
    assert_eq!(bar.cooldown_at(false, 71, later), (3_000, 8_000));

    // A different absolute deadline starts a new timer for the same spell.
    bar.apply_cooldowns(&update(later, true, 105_000, 107_000));
    assert_eq!(bar.cooldown_at(false, 71, later), (2_000, 2_000));

    // An explicit sparse renewal establishes a fresh duration.
    bar.apply_cooldowns(&update(later, false, 0, 6_000));
    assert_eq!(bar.cooldown_at(false, 71, later), (6_000, 6_000));

    // A snapshot that outlasts the previous sparse sample seeds a new timer.
    bar.apply_cooldowns(&update(later, true, 105_000, 112_000));
    assert_eq!(bar.cooldown_at(false, 71, later), (7_000, 7_000));

    // A cooldown already expired locally cannot carry its duration forward.
    bar.apply_cooldowns(&update(later, false, 0, 6_000));
    let expired = later + Duration::from_secs(6);
    bar.apply_cooldowns(&update(expired, true, 111_000, 112_000));
    assert_eq!(bar.cooldown_at(false, 71, expired), (1_000, 1_000));
}
