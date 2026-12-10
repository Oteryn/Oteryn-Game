use oteryn_client_runtime::{
    spell::{ActorCooldown, ActorCooldownKind, ActorCooldownUpdate, ActorCooldowns},
    spell_catalog::CatalogState,
};
use oteryn_client_ui::spell_action_bar::{ActionBarPanel, cooldown_icons_at};
use std::{
    num::NonZeroU32,
    time::{Duration, Instant},
};

#[test]
fn simultaneous_spell_and_group_countdowns_round_at_millisecond_boundaries() {
    let received_at = Instant::now();
    let mut panel = ActionBarPanel::default();
    let spell = NonZeroU32::new(71).unwrap_or(NonZeroU32::MIN);
    // Light Healing has a 1-second spell cooldown and a simultaneous 1-second Healing
    // group cooldown. https://tibia.fandom.com/wiki/Light_Healing
    panel.apply_cooldowns(&ActorCooldownUpdate {
        value: ActorCooldowns {
            server_now_ms: 0,
            rtt_ms: None,
            entries: vec![
                ActorCooldown {
                    kind: ActorCooldownKind::Spell,
                    id: spell.get(),
                    expires_at_ms: 1000,
                },
                ActorCooldown {
                    kind: ActorCooldownKind::Group,
                    id: 2,
                    expires_at_ms: 1000,
                },
            ],
        },
        received_at,
        snapshot: false,
    });

    for (elapsed_us, remaining_ms) in [
        (0, 1000),
        (999, 1000),
        (1000, 999),
        (999_999, 1),
        (1_000_000, 0),
    ] {
        let now = received_at + Duration::from_micros(elapsed_us);
        assert_eq!(panel.remaining_ms_at(spell, &[2], now), remaining_ms);
        let icons = cooldown_icons_at(&panel, &CatalogState::default(), now);
        let observed: Vec<_> = icons
            .iter()
            .map(|icon| {
                (
                    icon.group,
                    icon.id,
                    icon.remaining_ms,
                    u64::from(icon.overlay_per_mille),
                )
            })
            .collect();
        let mut expected = vec![(true, 2, remaining_ms, remaining_ms)];
        if remaining_ms > 0 {
            expected.push((false, spell.get(), remaining_ms, remaining_ms));
        }
        assert_eq!(observed, expected, "after {elapsed_us} microseconds");
    }
}
