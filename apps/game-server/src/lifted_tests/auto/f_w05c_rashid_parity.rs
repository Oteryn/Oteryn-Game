use crate::foundation::{MovementFacing, MovementLocalPosition, NpcPlacement};
use crate::node::serve::bundle_npcs::tests::place_rashid_for_clock_test;
use std::time::{SystemTime, UNIX_EPOCH};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const DAY_MS: u64 = 86_400_000;
// Crystal 201189f8, data-global/scripts/globalevents/spawn/rashid.lua:2-8.
// Ordered from Unix day zero (Thursday). Oteryn uses UTC midnight for the donor's
// local-calendar switch at 00:01 (lines 41 and 59).
const ANCHORS: [(u16, u16, i8); 7] = [
    (33_066, 32_879, 6),
    (33_235, 32_483, 7),
    (33_166, 31_810, 6),
    (32_328, 31_782, 6),
    (32_207, 31_155, 7),
    (32_300, 32_837, 7),
    (32_577, 32_753, 7),
];

#[test]
fn f_w05c_bundle_boot_uses_the_crystal_anchor_for_the_utc_weekday() -> TestResult {
    const PROBE: &str = "OTERYN_F_W05C_RASHID_PARITY_PROBE";
    const CLOCK: &str = "OTERYN_QUALIFICATION_CLOCK_FILE";
    if std::env::var_os(PROBE).is_some() {
        assert_boot_anchor(0)?;
        #[cfg(feature = "qualification-clock")]
        {
            let path = std::env::var_os(CLOCK).ok_or("qualification clock path")?;
            let first_day = wall_ms()? / DAY_MS + 2;
            for day in first_day..first_day + 7 {
                let midnight = day * DAY_MS;
                // Keep enough time on each side for placement on a loaded runner.
                for target in [midnight - 60_000, midnight + 60_000] {
                    let offset = target.checked_sub(wall_ms()?).ok_or("future probe")?;
                    std::fs::write(&path, offset.to_string())?;
                    assert_boot_anchor(offset)?;
                }
            }
        }
        return Ok(());
    }

    let (_, module) = module_path!().split_once("::").ok_or("test module")?;
    let name = format!("{module}::f_w05c_bundle_boot_uses_the_crystal_anchor_for_the_utc_weekday");
    let timezone = if wall_ms()? % DAY_MS < DAY_MS / 2 {
        "Etc/GMT+12"
    } else {
        "Pacific/Kiritimati"
    };
    let mut child = std::process::Command::new(std::env::current_exe()?);
    child
        .args(["--exact", &name, "--nocapture"])
        .env(PROBE, "1")
        .env("TZ", timezone)
        .env_remove(CLOCK);
    #[cfg(feature = "qualification-clock")]
    let clock = tempfile::NamedTempFile::new()?;
    #[cfg(feature = "qualification-clock")]
    child.env(CLOCK, clock.path());
    assert!(child.status()?.success());
    Ok(())
}

fn assert_boot_anchor(offset: u64) -> TestResult {
    let day = (wall_ms()? + offset) / DAY_MS;
    let placements = ANCHORS
        .into_iter()
        .map(|(x, y, z)| NpcPlacement {
            x,
            y,
            floor: -z,
            direction: MovementFacing::South,
        })
        .collect();
    let actual = place_rashid_for_clock_test(placements)?;
    let (x, y, z) = ANCHORS[usize::try_from(day % 7)?];
    assert_eq!(
        actual,
        MovementLocalPosition {
            x: i32::from(x),
            y: i32::from(y),
            floor: i16::from(z)
        },
        "UTC Unix day {day}"
    );
    Ok(())
}

fn wall_ms() -> TestResult<u64> {
    Ok(u64::try_from(
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis(),
    )?)
}
