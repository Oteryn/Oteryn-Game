//! The default toolbar under a real pointer at the largest usual interface scale.
use super::*;

fn scaled(size: [u32; 2], percent: u16) -> TestResult<(Client, f32)> {
    let mut client = Client::new(size, |owner, _| {
        owner.settings.preferences.interface_scale = percent;
        Ok(())
    })?;
    client.shown("Options", |app| find(app, "Options"))?;
    let scale = client.app.world().resource::<UiScale>().0;
    Ok((client, scale))
}

/// OTClient's `displayScale` enlarges the whole interface; no button may leave the window or
/// slip under another panel.
#[test]
fn every_default_button_is_reachable_at_one_and_a_half_times_the_size() -> TestResult {
    scenario(|| {
        let mut faults = Vec::new();
        for size in SIZES {
            let (_, usual) = scaled(size, 100)?;
            let (mut client, large) = scaled(size, 150)?;
            assert!(
                (large / usual - 1.5).abs() < 0.02,
                "{size:?}: {large} is not half as large again as {usual}"
            );
            for id in DEFAULT.iter().copied().chain(FIXED) {
                if let Err(fault) = client.reach(id, |app| find(app, id)) {
                    faults.push(fault.to_string());
                }
            }
        }
        if faults.is_empty() {
            Ok(())
        } else {
            Err(faults.join("\n").into())
        }
    })
}
