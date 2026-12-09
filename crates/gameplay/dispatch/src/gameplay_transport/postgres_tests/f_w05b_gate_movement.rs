use super::TestResult;
use super::daily_world_gates_fixtures::scenario;
use super::fixture::id;
use super::kill_reward_e2e_fixtures::scenario_thread;
use crate::foundation::MovementLocalPosition;
use oteryn_gameplay_world_change::daily::roll_calendar;

const THAIS: &str = "fury_gates/thais";
const DARASHIA_NORTH: &str = "nightmare_isle/darashia-north";
const ORIGIN: MovementLocalPosition = position(100, 100, 7);
const GATE_TILE: MovementLocalPosition = position(101, 100, 7);

const fn position(x: i32, y: i32, floor: i16) -> MovementLocalPosition {
    MovementLocalPosition { x, y, floor }
}

#[test]
fn f_w05b_closed_fury_day_allows_return_and_open_day_enforces_requirements() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("f-w05b-fury-admission", || {
        let active = roll_calendar(&id(42), 14, 6, 13);
        let closed = roll_calendar(&id(42), 2, 6, 14);
        assert_eq!(active.fury_gates, Some(THAIS));
        assert_eq!(closed.fury_gates, None);
        assert_eq!(closed.exit_layers(), [THAIS]);

        // Crystal 201189f8 fury_gates.lua:5-16 supplies the Thais return.
        // TibiaWiki Fury Gates gives the Premium, promotion, and level 60 requirements.
        for (day, action, eligible, expected) in [
            (closed, 9710, true, GATE_TILE),
            (closed, 9715, false, position(32265, 32164, 7)),
            (active, 9710, false, ORIGIN),
            (active, 9710, true, position(33290, 31786, 13)),
        ] {
            scenario(
                Some(action),
                None,
                day.fury_exit,
                day.fury_gates.is_some(),
                expected,
                eligible,
            )?;
        }
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w05b_closed_fury_day_allows_return_and_open_day_enforces_requirements"
        );
        Ok(())
    })
}

#[test]
fn f_w05b_nightmare_placements_stop_teleporting_when_their_layer_is_no_longer_selected()
-> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("f-w05b-nightmare-selection", || {
        let selected = roll_calendar(&id(42), 1, 6, 13);
        let rotated = roll_calendar(&id(42), 5, 6, 14);
        assert_eq!(selected.nightmare_isles, DARASHIA_NORTH);
        assert_eq!(rotated.nightmare_isles, "nightmare_isle/ankrahmun-north");

        // Crystal 201189f8 nightmare_isles.lua:5-9,75-92 supplies the
        // city return and ladder. The unique entrance IDs bind the same landing.
        for (action, unique, landing) in [
            (None, Some(64002), position(33497, 32616, 8)),
            (None, Some(64003), position(33497, 32616, 8)),
            (None, Some(35020), position(33215, 32273, 7)),
            (Some(64103), None, position(33475, 32641, 10)),
        ] {
            for (day, expected) in [(selected, landing), (rotated, GATE_TILE)] {
                scenario(
                    action,
                    unique,
                    DARASHIA_NORTH,
                    day.nightmare_isles == DARASHIA_NORTH,
                    expected,
                    false,
                )?;
            }
        }
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w05b_nightmare_placements_stop_teleporting_when_their_layer_is_no_longer_selected"
        );
        Ok(())
    })
}
