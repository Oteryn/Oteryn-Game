use super::*;
#[test]
fn lua_battle_click_respects_shift_and_swapped_buttons() {
    for swapped in [false, true] {
        let primary = usize::from(swapped);
        let secondary = 1 - primary;
        let mut row = Chord::default();
        assert_eq!(
            row.release_action(primary, swapped, false),
            RowRelease::Activate
        );
        assert_eq!(row.release_action(primary, swapped, true), RowRelease::Look);
        for shift in [false, true] {
            assert_eq!(
                row.release_action(secondary, swapped, shift),
                RowRelease::Menu
            );
        }
    }
}

#[test]
fn lua_battle_chord_looks_once_and_suppresses_only_the_other_release() {
    for first in [0, 1] {
        for shift in [false, true] {
            let mut row = Chord {
                held: [true; 2],
                chord: true,
                suppress: false,
            };
            assert_eq!(row.release_action(first, false, shift), RowRelease::Look);
            assert!(row.suppress);
            assert_eq!(
                row.release_action(1 - first, false, shift),
                RowRelease::Ignore
            );
            assert_eq!(row.held, [false; 2]);
            assert!(!row.suppress);
            assert_eq!(row.release_action(0, false, false), RowRelease::Activate);
        }
    }
}

#[test]
fn otui_reorders_filter_actions_with_their_icons_across_rows() {
    let defaults = battle_filters(None);
    let mut clicks = defaults.map(|spec| (spec.id, "Filter"));
    clicks.swap(0, 9);
    clicks.swap(4, 11);
    let imported = battle_filters(Some(&clicks));
    assert_eq!(imported[0].filter, Filter::NonSkull);
    assert_eq!(imported[0].icon, "battle-filter-non-skull");
    assert_eq!(imported[9].filter, Filter::Players);
    assert_eq!(imported[4].filter, Filter::Guild);
    assert_eq!(imported[11].filter, Filter::Vocation(1));
    let list = BattleListPreferences {
        hide_non_skull: true,
        ..Default::default()
    };
    assert!(hidden(imported[0].filter, &list));
    assert!(!hidden(imported[9].filter, &list));
}

#[test]
fn invalid_battle_clicks_fall_back_to_the_entire_default_grid() {
    let defaults = battle_filters(None);
    let mut clicks = defaults.map(|spec| (spec.id, "Filter"));
    clicks.reverse();
    assert_eq!(battle_filters(Some(&clicks[..11])), defaults);
    let mut extra = clicks.to_vec();
    extra.push(clicks[0]);
    assert_eq!(battle_filters(Some(&extra)), defaults);
    for bad in [clicks[0], ("unknown", "Filter"), ("hidePlayers", "Attack")] {
        clicks[11] = bad;
        assert_eq!(battle_filters(Some(&clicks)), defaults);
    }
}

#[test]
fn filter_and_menu_labels_follow_the_active_language() {
    for (en, pl) in [
        ("Hide players", "Ukryj graczy"),
        ("Hide knights", "Ukryj rycerzy"),
        ("Hide NPCs", "Ukryj NPC"),
        ("Hide party members", "Ukryj członków drużyny"),
        ("Next target", "Następny cel"),
        ("Edit Lists…", "Edytuj listy…"),
    ] {
        assert_eq!(
            localization::with_language(Language::Pl, || battle_label(en)),
            pl
        );
        assert_eq!(
            localization::with_language(Language::En, || battle_label(en)),
            en
        );
    }
}

#[test]
fn battle_header_exposes_hover_help_for_all_twelve_filters()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _, _) = super::super::tests::app()?;
    let world = app.world_mut();
    let hints = world
        .query::<(&HudAction, &FilterButton, &bevy::picking::hover::Hovered)>()
        .iter(world)
        .filter_map(|(action, button, _)| {
            matches!(action.command, Command::BattleFilter(_)).then_some(button.0)
        })
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(hints.len(), 12);
    assert!(hints.contains(battle_label("Hide players")));
    assert!(hints.contains(battle_label("Hide monsters")));
    Ok(())
}

#[test]
fn combat_hud_rejects_pvp_changes_without_negotiated_state() {
    let (link, mut incoming, _outbox) = crate::play::play_channel();
    request_pvp(&link, Some(false), None);
    request_pvp(&link, None, Some(3));
    assert!(incoming.try_recv().is_err());
    assert!(!link.pvp_expert_panel().pending);
}
#[test]
fn secure_toggle_and_all_expert_modes_follow_confirmed_state() {
    use oteryn_client_runtime::pvp_expert::{ExpertFightModes, ExpertMode, attack::FightModes};
    for expert in [
        ExpertMode::Dove,
        ExpertMode::WhiteHand,
        ExpertMode::YellowHand,
        ExpertMode::RedFist,
    ] {
        for secure in [false, true] {
            let controls = pvp_controls(ExpertFightModes {
                modes: FightModes {
                    fight_mode: FightMode::Balanced,
                    chase: ChaseMode::Stand,
                    secure,
                },
                expert,
            });
            assert!(matches!(controls[0].0, Command::Secure(value) if value != secure));
            assert_eq!(controls[0].2, secure);
            assert_eq!(controls[1..].iter().filter(|control| control.2).count(), 1);
            assert!(
                matches!(controls[expert as usize + 1].0, Command::Expert(value) if value == expert as u8)
            );
        }
    }
}
