use oteryn_gameplay_world_change::daily::{OrientalTraderTown, roll_calendar};

#[test]
fn pinned_server_save_calendar_selects_daily_gate_variants_and_keeps_closed_returns() {
    let world = [42; 16];
    // Crystal 201189f8 fury_gates.lua:5-16 and nightmare_isles.lua:5-9 give
    // the variant order. TibiaWiki's Fury Gates page describes the chance
    // that the entrance opens. The selected return survives a closed day.
    for (epoch, fury_return, fury_open, nightmare) in [
        (
            1,
            "fury_gates/carlin",
            false,
            "nightmare_isle/ankrahmun-north",
        ),
        (
            2,
            "fury_gates/porthope",
            false,
            "nightmare_isle/darashia-west",
        ),
        (
            3,
            "fury_gates/kazordoon",
            false,
            "nightmare_isle/darashia-north",
        ),
        (
            4,
            "fury_gates/carlin",
            true,
            "nightmare_isle/ankrahmun-north",
        ),
        (
            5,
            "fury_gates/abdendriel",
            false,
            "nightmare_isle/darashia-west",
        ),
        (
            6,
            "fury_gates/ankrahmun",
            false,
            "nightmare_isle/darashia-west",
        ),
        (
            7,
            "fury_gates/libertybay",
            false,
            "nightmare_isle/darashia-west",
        ),
        (9, "fury_gates/thais", false, "nightmare_isle/darashia-west"),
        (
            11,
            "fury_gates/venore",
            false,
            "nightmare_isle/darashia-north",
        ),
        (
            12,
            "fury_gates/edron",
            true,
            "nightmare_isle/ankrahmun-north",
        ),
        (
            14,
            "fury_gates/darashia",
            false,
            "nightmare_isle/darashia-west",
        ),
    ] {
        let changes = roll_calendar(&world, epoch, 6, 13);
        assert_eq!(changes.reset_epoch, epoch);
        assert_eq!(
            changes.fury_gates,
            fury_open.then_some(fury_return),
            "epoch {epoch}"
        );
        assert_eq!(changes.exit_layers(), [fury_return], "epoch {epoch}");
        let mut active = if fury_open {
            vec![fury_return, nightmare]
        } else {
            vec![nightmare]
        };
        // q115 train 3's daily draws follow: admitted encounters (Spider Nest),
        // River Runs Deep and Down the Drain, each from its committed selection.
        active.extend(
            oteryn_gameplay_world_change::owner::encounters::definitions()
                .iter()
                .filter_map(|encounter| encounter.layer(changes.encounters)),
        );
        active.extend(changes.river_flowing.map(|flowing| {
            if flowing {
                "river_runs_deep/flowing"
            } else {
                "river_runs_deep/dry"
            }
        }));
        active.extend(changes.down_the_drain.map(|drained| {
            if drained {
                "down_the_drain/drained"
            } else {
                "down_the_drain/flooded"
            }
        }));
        // Spirit Grounds opens one rotating passage on every committed reset.
        let spirit = changes
            .spirit_grounds_binding()
            .map(|(_, gate, _)| gate.layer.as_str());
        assert!(spirit.is_some(), "epoch {epoch}: spirit grounds passage");
        active.extend(spirit);
        assert_eq!(changes.layers(), active, "epoch {epoch}");
    }
}

#[test]
fn pinned_server_save_draws_follow_the_donor_calendar_and_chance_rules() {
    let world = [42; 16];
    // Crystal 201189f8 thawing.lua:2, their_masters_voice.lua:4,
    // oriental_trader.lua:3,13,17,21,44, grimvale_respawn_event.lua:3,
    // and raids/world_changes/flower_month.lua:63.
    for (epoch, month, day, thawed, fungus, trader, full_moon, flowers) in [
        (3, 5, 31, true, false, None, false, false),
        (
            5,
            6,
            1,
            false,
            true,
            Some(OrientalTraderTown::Ankrahmun),
            false,
            true,
        ),
        (
            7,
            6,
            13,
            false,
            true,
            Some(OrientalTraderTown::Carlin),
            true,
            true,
        ),
        (
            12,
            6,
            14,
            false,
            false,
            Some(OrientalTraderTown::LibertyBay),
            false,
            true,
        ),
        (17, 7, 1, false, false, None, false, false),
        (26, 7, 13, false, false, None, true, false),
    ] {
        let changes = roll_calendar(&world, epoch, month, day);
        assert_eq!(
            (
                changes.thawing,
                changes.their_masters_voice,
                changes.oriental_trader,
                changes.grimvale_full_moon,
                changes.flower_month
            ),
            (thawed, fungus, trader, full_moon, flowers),
            "epoch {epoch}, {month}/{day}"
        );
    }
}
