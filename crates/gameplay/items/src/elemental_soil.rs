//! Crystal 201189f8 elemental_spheres/soils1.lua and items.xml:20982-20994.
//! Energy soil preserves its altar; the durable craft owner adds the combat field.
oteryn_gameplay_domain::content_profile!(include_str!("../../../../content/items/elemental-soils.json"),
    charges: [(u16,u16,u16);3],
    energy: (u16,u16),
    decay_ms: i64,
);

#[test]
fn loads_elemental_soils() -> Result<(), serde_json::Error> {
    let json: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../content/items/elemental-soils.json"
    ))?;
    assert_eq!(
        json,
        serde_json::json!({
            "charges": PROFILE.charges,
            "energy": PROFILE.energy,
            "decay_ms": PROFILE.decay_ms,
        })
    );
    Ok(())
}

use crate::fishing::GatheringAttempt;

/// Soil, inactive target, charged target. Each charged object decays in 120 seconds.
pub const CHARGES: [(u16, u16, u16); 3] = PROFILE.charges;

pub fn charge(soil: u16, target: u16) -> Option<GatheringAttempt> {
    if soil == PROFILE.energy.0 && target == PROFILE.energy.1 {
        return Some(GatheringAttempt {
            after: Some(PROFILE.energy.1),
            yield_item: None,
            consumes_bait: true,
        });
    }
    let (_, _, after) = CHARGES
        .iter()
        .find(|(item, before, _)| *item == soil && *before == target)?;
    Some(GatheringAttempt {
        after: Some(*after),
        yield_item: None,
        consumes_bait: true,
    })
}

pub fn decays(charged: u16) -> Vec<(u32, i64)> {
    CHARGES
        .iter()
        .find(|(_, _, after)| *after == charged)
        .map(|(_, before, _)| vec![(u32::from(*before), PROFILE.decay_ms)])
        .unwrap_or_default()
}
