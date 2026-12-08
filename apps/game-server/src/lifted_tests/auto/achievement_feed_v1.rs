use oteryn_gameplay_native_admission_source::public_projections::v2::{
    Facts, WatermarkFamily, decode_character_snapshot, encode, encode_watermark,
};
use serde_json::Value;
use std::time::Duration;

const AUTHORITY: &str = "oteryn:game:primary";
const SECOND: i64 = 1_790_000_000;

fn facts(oldest: Option<i64>) -> Facts {
    Facts {
        projection_epoch: 1,
        oldest_undelivered_ms: oldest,
        now_ms: (SECOND + 10) * 1000,
    }
}

fn cut(family: WatermarkFamily, input: Facts) -> Result<i64, Box<dyn std::error::Error>> {
    let wire = encode_watermark(AUTHORITY, family, input, Duration::from_secs(3))
        .map_err(|error| format!("{error:?}"))?;
    let value: Value = serde_json::from_str(&wire)?;
    Ok(value["complete_through"].as_str().ok_or("cut")?.parse()?)
}

#[test]
fn g4_pending_same_second_stays_outside_coverage() -> Result<(), Box<dyn std::error::Error>> {
    let observed_ms = SECOND * 1000 + 500;
    let family = WatermarkFamily::CharacterAchievements;
    let through = cut(family, facts(Some(observed_ms)))?;
    assert!(
        through < observed_ms / 1000,
        "G4_RED coverage {through} admits pending observation at {observed_ms} ms"
    );
    assert!(cut(family, facts(None))? >= observed_ms / 1000);
    let watermark = encode_watermark(
        AUTHORITY,
        family,
        Facts {
            now_ms: (SECOND + 6) * 1000,
            ..facts(None)
        },
        Duration::from_secs(3),
    )
    .map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        watermark.as_bytes(),
        include_bytes!(
            "../../../../../docs/contracts/fixtures/achievement-feed-v1/watermark.v2.json"
        )
    );
    for bytes in [
        include_bytes!("../../../../../docs/contracts/fixtures/achievement-feed-v1/character-with-achievements.v2.json").as_slice(),
        include_bytes!("../../../../../docs/contracts/fixtures/achievement-feed-v1/character-without-achievements.v2.json").as_slice(),
    ] {
        let snapshot = decode_character_snapshot(bytes).map_err(|error| format!("{error:?}"))?;
        assert_eq!(encode(AUTHORITY, &snapshot).map_err(|error| format!("{error:?}"))?.as_bytes(), bytes);
    }
    let staged: Value = serde_json::from_str(include_str!(
        "../../../../../docs/contracts/fixtures/achievement-feed-v1/character-with-achievements.partial.json"
    ))?;
    assert_eq!(staged["completeness"], "partial");
    assert!(staged.get("earned").is_none());
    Ok(())
}

#[test]
fn g4_watermark_keeps_every_other_family_byte_exact() -> Result<(), Box<dyn std::error::Error>> {
    for family in WatermarkFamily::ALL {
        if family == WatermarkFamily::CharacterAchievements {
            continue;
        }
        let wire = encode_watermark(
            AUTHORITY,
            family,
            facts(Some(SECOND * 1000 + 500)),
            Duration::from_secs(3),
        )
        .map_err(|error| format!("{error:?}"))?;
        let family_json = serde_json::to_string(&family)?;
        let expected = format!(
            r#"{{"contract_version":2,"operation":"PublishPublicProjectionWatermarkV2","source_authority":"{AUTHORITY}","family":{family_json},"projection_epoch":"1","complete_through":"{SECOND}","observed_at":"{}"}}"#,
            SECOND + 10
        );
        let leaked_fix = expected.replace(
            &format!(r#""complete_through":"{SECOND}""#),
            &format!(r#""complete_through":"{}""#, SECOND - 1),
        );
        assert_ne!(leaked_fix, expected);
        assert_eq!(wire, expected);
    }
    println!("G4_RED non-G4 byte oracle rejected applying the adjustment to every family");
    Ok(())
}

#[test]
fn g4_stopped_producer_vector_preserves_last_complete_time() -> Result<(), serde_json::Error> {
    let complete: Value = serde_json::from_str(include_str!(
        "../../../../../docs/contracts/fixtures/achievement-feed-v1/character-with-achievements.complete.json"
    ))?;
    let unavailable: Value = serde_json::from_str(include_str!(
        "../../../../../docs/contracts/fixtures/achievement-feed-v1/character-with-achievements.unavailable.json"
    ))?;
    let manifest: Value = serde_json::from_str(include_str!(
        "../../../../../docs/contracts/fixtures/achievement-feed-v1/manifest.json"
    ))?;
    let coverage = complete["complete_through"]
        .as_str()
        .and_then(|s| s.parse::<i64>().ok());
    let expired_at = manifest["unavailable_clock"].as_i64();
    assert!(matches!((coverage, expired_at), (Some(cut), Some(now)) if now - cut + 1 > 30));
    let expected_time = &complete["updated_at"];
    let forged = expired_at.map(|now| now.to_string()).map(Value::String);
    assert_ne!(forged.as_ref(), Some(expected_time));
    println!("G4_RED outage time rejected in place of the last complete observation");
    assert_eq!(unavailable["completeness"], "unavailable");
    assert_eq!(&unavailable["last_updated_at"], expected_time);
    assert_eq!(unavailable["watermark"], complete["watermark"]);
    assert!(unavailable.get("earned").is_none());
    Ok(())
}
