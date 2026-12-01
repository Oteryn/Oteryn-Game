//! Migrations 2770 and 3536 convert legacy domain cells and remap stored Gem Vessel boards.
use super::TestResult;
use super::fixture::{Harness, debug, run};
use oteryn_gameplay_progression::{
    atelier::{
        AtelierState, Gem, GemQuality,
        vessels::{self, GemVessels, NO_GEM_VESSELS, from_legacy_cells},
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

fn state(gems: &[([u8; 16], GemQuality)]) -> serde_json::Value {
    let gems: serde_json::Map<String, serde_json::Value> = gems
        .iter()
        .map(|(id, quality)| {
            let quality = match quality {
                GemQuality::Lesser => "Lesser",
                GemQuality::Regular => "Regular",
                GemQuality::Greater => "Greater",
            };
            (
                u128::from_be_bytes(*id).to_string(),
                serde_json::json!({ "quality": quality, "domain": "Green" }),
            )
        })
        .collect();
    serde_json::json!({ "gems": gems })
}

async fn convert(
    h: &Harness,
    cells: [Option<[u8; 16]>; 4],
    atelier: &serde_json::Value,
) -> Result<GemVessels, sqlx::Error> {
    let converted: serde_json::Value =
        sqlx::query_scalar("SELECT game_wheel_winter_vessels(game_wheel_gem_vessels_from_legacy($1, $2))")
            .bind(serde_json::to_value(cells).map_err(|e| sqlx::Error::Decode(Box::new(e)))?)
            .bind(atelier)
            .fetch_one(&h.pool)
            .await?;
    serde_json::from_value(converted).map_err(|e| sqlx::Error::Decode(Box::new(e)))
}

fn refused(result: Result<GemVessels, sqlx::Error>) -> bool {
    result.err().is_some_and(|error| {
        error
            .as_database_error()
            .and_then(|db| db.code())
            .is_some_and(|code| code == "23514")
    })
}

#[test]
fn gem_vessel_migration_converts_legacy_domain_cells_like_the_server() -> TestResult {
    run(async |admin| {
        let h = Harness::create(admin, "gem_vessel_migration", false).await?;
        let gems = [
            (gem(1), GemQuality::Regular),
            (gem(2), GemQuality::Regular),
            (gem(3), GemQuality::Lesser),
            (gem(4), GemQuality::Greater),
        ];
        let atelier = state(&gems);
        let quality_of = |id: [u8; 16]| {
            gems.iter()
                .find(|(gem, _)| *gem == id)
                .map(|(_, quality)| *quality)
        };
        for cells in [
            [Some(gem(1)), None, Some(gem(2)), Some(gem(3))],
            [Some(gem(4)), Some(gem(3)), Some(gem(2)), Some(gem(1))],
            [None, None, None, Some(gem(4))],
        ] {
            let server = from_legacy_cells(&NO_GEM_VESSELS, &cells, quality_of)
                .ok_or("server conversion refused a stored legacy vector")?;
            assert_eq!(convert(&h, cells, &atelier).await?, server);
            let kept = server.iter().flatten().count();
            assert_eq!(kept, cells.iter().flatten().count(), "no gem is dropped");
        }
        assert_eq!(
            convert(&h, [None; 4], &serde_json::Value::Null).await?,
            NO_GEM_VESSELS,
            "a Character without Atelier state keeps empty vessels"
        );
        // A gem the Atelier state does not know, or one listed twice, stops the migration.
        assert!(refused(
            convert(&h, [Some(gem(9)), None, None, None], &atelier).await
        ));
        assert!(refused(
            convert(&h, [Some(gem(1)), Some(gem(1)), None, None], &atelier).await
        ));
        let full = (1..=12_u8).map(gem).collect::<Vec<_>>();
        let migrated: serde_json::Value = sqlx::query_scalar("SELECT game_wheel_winter_vessels($1)")
            .bind(serde_json::to_value(&full)?)
            .fetch_one(&h.pool).await?;
        // Three old slot classes, in original occupancy order. Excess Lesser/Regular
        // gems leave the equipment vector and remain in the untouched Atelier inventory.
        assert_eq!(migrated, serde_json::to_value([1, 2, 3, 4, 6, 5, 9, 12].map(gem))?);
        let (default, slots): (String, String) = sqlx::query_as(
            "SELECT (SELECT column_default FROM information_schema.columns
                      WHERE table_name='game_character_wheel_receipts'
                        AND column_name='gem_vessels_after'),
                    (SELECT pg_get_constraintdef(oid) FROM pg_constraint
                      WHERE conname='game_wheel_vessels_slots')",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(default.matches("null").count(), 8, "new receipts default to empty slots");
        assert!(slots.contains("8"));
        h.cleanup().await
    })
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
        let mut effects = derive_runtime_effects(data.wheel(), &allocation, "knight", level, true, true)
            .ok_or("fully allocated knight Wheel effects")?;
        let wheel_health = effects.max_health;

        let mut legacy = [None; 12];
        let mut atelier = AtelierState {
            vocation: "knight".into(),
            ..Default::default()
        };
        let health_gem = gem(3);
        for (index, id) in [2, 5, 8, 11].into_iter().zip([gem(1), gem(2), health_gem, gem(4)]) {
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
            [None, None, Some(gem(1)), None, Some(gem(2)), None, Some(health_gem), Some(gem(4))]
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
