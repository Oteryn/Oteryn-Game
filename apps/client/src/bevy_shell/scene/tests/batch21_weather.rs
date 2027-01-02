//! Every weather the server can send, over the wire, as the layer that is drawn over the map.
use crate::bevy_shell::{
    click_harness::{TestResult, scenario},
    game_ui::live_client_tests::Server,
    owner::ActivePlay,
};
use oteryn_client_ui::world_weather::Sky;
use oteryn_session::{
    test_support::wire::DomainSnapshot,
    world_weather::{
        CAPABILITY_WORLD_WEATHER_V1, DELTA_TYPE_WORLD_WEATHER_V1, SNAPSHOT_TYPE_WORLD_WEATHER_V1,
        STATE_DOMAIN_WORLD_WEATHER, WorldWeather, encode_world_weather,
    },
};
use std::time::{Duration, Instant};

const CLEAR: u8 = 1;
/// The kinds of `world_weather_v1.proto` that are not clear. Heat haze lays nothing on the map.
const KINDS: [(u8, Option<Sky>); 8] = [
    (2, Some(Sky::Clouds)),
    (3, Some(Sky::Rain)),
    (4, Some(Sky::Storm)),
    (5, Some(Sky::Fog)),
    (6, Some(Sky::Snow)),
    (7, Some(Sky::Blizzard)),
    (8, None),
    (9, Some(Sky::Sandstorm)),
];

fn weather(kind: u8, intensity: u8) -> TestResult<Vec<u8>> {
    encode_world_weather(WorldWeather::Active {
        binding_token: [7; 32],
        absolute_slot: u64::from(kind),
        kind,
        intensity,
    })
    .map_err(|error| format!("{error:?}").into())
}

/// Runs frames until the sky is the wanted one.
fn await_sky(play: &mut ActivePlay, wanted: Option<(Sky, u8)>) -> TestResult {
    let deadline = Instant::now() + Duration::from_secs(30);
    while play.view.sky() != wanted {
        if Instant::now() >= deadline {
            return Err(format!("{:?} instead of {wanted:?}", play.view.sky()).into());
        }
        play.view
            .tick(&play.link)
            .map_err(|error| format!("{wanted:?}: {error:?}"))?;
        std::thread::yield_now();
    }
    Ok(())
}

#[test]
fn every_weather_of_the_server_has_its_layer() -> TestResult {
    scenario(|| {
        let clear = weather(CLEAR, 1)?;
        let (mut play, mut server) = Server::admit(
            &[6, CAPABILITY_WORLD_WEATHER_V1],
            &[DomainSnapshot {
                domain_id: STATE_DOMAIN_WORLD_WEATHER,
                revision: 0,
                snapshot_type: SNAPSHOT_TYPE_WORLD_WEATHER_V1,
                payload: &clear,
            }],
        )?;
        for _ in 0..10 {
            play.view
                .tick(&play.link)
                .map_err(|error| format!("{error:?}"))?;
        }
        let map = play.view.scene().atlas().rgba().to_vec();

        let mut revision = 0;
        let mut send = |payload: &[u8]| {
            let base = revision;
            revision += 1;
            server.push(
                STATE_DOMAIN_WORLD_WEATHER,
                base,
                DELTA_TYPE_WORLD_WEATHER_V1,
                payload,
            )
        };
        for (kind, sky) in KINDS {
            for intensity in [2, 3] {
                send(&weather(kind, intensity)?)?;
                await_sky(&mut play, sky.map(|sky| (sky, intensity)))?;
            }
            // Clear weather again leaves nothing of it.
            send(&clear)?;
            await_sky(&mut play, None)?;
        }
        assert!(
            play.view.scene().atlas().rgba() == map,
            "the sprites keep their colours"
        );
        Ok(())
    })
}
