//! Regression for Wheel effects after migrating a legacy Gem Vessel board.
use super::TestResult;
use super::fixture::{Harness, debug, run};
use oteryn_gameplay_progression::{
    atelier::{
        AtelierState, Gem, GemQuality,
        vessels::{self, GemVessels},
    },
    wheel::{WHEEL_LEVEL_OFFSET, WheelAllocation, WheelSlots},
    wheel_effects::derive_runtime_effects,
    wheel_gem_data::WheelGemData,
};

fn gem(tag: u8) -> [u8; 16] {
    let mut id = [0_u8; 16];
    id[0] = 0x01;
    id[15] = tag;
    id
}

#[test]
fn gem_vessel_migration_preserves_greater_gem_hit_points() -> TestResult {
    run(async |admin| {
        let h = Harness::create(admin, "gem_vessel_migration_effects", false).await?;
        let data = WheelGemData::embedded().map_err(debug)?;
        let rules = data.wheel_ruleset().map_err(debug)?;
        let slots = WheelSlots::new(rules.capacities()).map_err(debug)?;
        let level = slots.total() + WHEEL_LEVEL_OFFSET;
        let allocation = WheelAllocation {
            wheel_ruleset_revision: Some(data.revision().into()),
            wheel_revision: 1,
            slots,
            current: true,
        };
        let mut effects =
            derive_runtime_effects(data.wheel(), &allocation, "knight", level, true, true)
                .ok_or("fully allocated knight Wheel effects")?;
        let wheel_health = effects.max_health;

        let mut legacy = [None; 12];
        let mut atelier = AtelierState {
            vocation: "knight".into(),
            ..Default::default()
        };
        let health_gem = gem(3);
        for (index, id) in [2, 5, 8, 11]
            .into_iter()
            .zip([gem(1), gem(2), health_gem, gem(4)])
        {
            legacy[index] = Some(id);
            let id_key = u128::from_be_bytes(id);
            atelier.gems.insert(
                id_key,
                Gem {
                    id: id_key,
                    quality: GemQuality::Greater,
                    mods: vec![if id == health_gem { 31 } else { 3 }, 0, 0],
                    locked: false,
                    vessel: false,
                    slot: None,
                    ruleset_revision: data.revision().into(),
                },
            );
        }
        let migrated: serde_json::Value =
            sqlx::query_scalar("SELECT game_wheel_winter_vessels($1)")
                .bind(serde_json::to_value(legacy)?)
                .fetch_one(&h.pool)
                .await?;
        let migrated: GemVessels = serde_json::from_value(migrated)?;
        assert_eq!(
            migrated,
            [
                None,
                None,
                Some(gem(1)),
                None,
                Some(gem(2)),
                None,
                Some(health_gem),
                Some(gem(4))
            ]
        );

        vessels::project(&mut atelier, &migrated);
        effects
            .contribute_gems(&atelier, &data, &allocation)
            .ok_or("cast contribution from migrated vessels")?;
        assert_eq!(effects.sockets.effective_grades.len(), 4);
        assert_eq!(effects.max_health, wheel_health + 300);
        eprintln!("GEM_VESSEL_MIGRATION_EFFECTS POSTGRES_CASE_COMPLETED");
        h.cleanup().await
    })
}
