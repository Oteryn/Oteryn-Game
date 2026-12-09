use oteryn_gameplay_weather::shipped;
use oteryn_protocol_oteryn::{world_spatial::ActorPosition, world_weather::WorldWeather};

#[test]
fn shipped_areas_draw_distinct_weather_at_the_same_period_boundary() -> Result<(), &'static str> {
    // Tibia's https://tibia.fandom.com/wiki/Mini_World_Changes describes local events.
    // The source review in docs/reference/weather-presets.md found no equivalent schedule
    // or intensity values. These vectors pin the shipped D1448 Oteryn weather design.
    let source = shipped().ok_or("shipped weather source")?;
    let thais = ActorPosition {
        x: 32369,
        y: 32241,
        floor: 7,
    };
    let ankrahmun = ActorPosition {
        x: 33141,
        y: 32829,
        floor: 7,
    };
    let binding_token = [
        0x95, 0xb2, 0xf6, 0xfe, 0x17, 0xf7, 0xd2, 0x98, 0xda, 0xb5, 0xfe, 0x47, 0x32, 0xae, 0x36,
        0xf2, 0x27, 0x72, 0x7e, 0xf7, 0x98, 0x2e, 0x8d, 0x40, 0x7c, 0xb4, 0xe3, 0x4d, 0x32, 0x4a,
        0x65, 0xa8,
    ];
    for (position, utc_ms, absolute_slot, kind, intensity) in [
        (thais, 10_799_999, 11, 3, 2),
        (thais, 10_800_000, 12, 1, 2),
        (ankrahmun, 10_799_999, 10, 1, 1),
        (ankrahmun, 10_800_000, 12, 8, 3),
    ] {
        assert_eq!(
            source.observe(position, utc_ms),
            WorldWeather::Active {
                binding_token,
                absolute_slot,
                kind,
                intensity
            },
            "{position:?} at {utc_ms} ms",
        );
    }
    Ok(())
}
