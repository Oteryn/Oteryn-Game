use oteryn_client::play::{PlayEvent, play_channel, run_session};
use oteryn_client_ui::cyclopedia_character::{Intent, panel_text};
use oteryn_session::test_support::wire;
use oteryn_session::{read_frame, write_frame};
use wire::cyclopedia_character::CharacterTab;
use wire::presentation::{self, PresentationSource};

#[path = "../../../crates/client-play/src/features/0086-house-transfer/tests/refusal_peer.rs"]
mod peer_fixture;

// Captured by the native PostgreSQL swing test using OTERYN_C03_CAPTURE_DIR.
const INITIAL_VITALS: &[u8] = &[8, 1, 16, 150, 1, 32, 55, 40, 100, 56, 1];
const OFFENCE_RESULT: &[u8] = &[
    8, 8, 16, 1, 24, 1, 34, 189, 3, 8, 1, 16, 1, 42, 182, 3, 8, 89, 185, 90, 92, 162, 1, 0, 0, 2,
    0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 46, 1, 1, 144, 5, 16, 0, 0, 0, 0, 0, 2, 1, 80,
    195, 0, 0, 0, 0, 0, 0, 3, 1, 64, 66, 15, 0, 0, 0, 0, 0, 4, 1, 0, 0, 0, 0, 0, 0, 0, 0, 5, 0, 6,
    0, 7, 1, 224, 200, 16, 0, 0, 0, 0, 0, 8, 1, 160, 134, 1, 0, 0, 0, 0, 0, 9, 1, 64, 66, 15, 0, 0,
    0, 0, 0, 10, 1, 0, 0, 0, 0, 0, 0, 0, 0, 11, 0, 12, 1, 32, 161, 7, 0, 0, 0, 0, 0, 13, 1, 32,
    161, 7, 0, 0, 0, 0, 0, 14, 1, 0, 0, 0, 0, 0, 0, 0, 0, 15, 0, 16, 1, 32, 161, 7, 0, 0, 0, 0, 0,
    17, 1, 32, 161, 7, 0, 0, 0, 0, 0, 18, 1, 0, 0, 0, 0, 0, 0, 0, 0, 19, 0, 20, 1, 0, 0, 0, 0, 0,
    0, 0, 0, 21, 1, 0, 0, 0, 0, 0, 0, 0, 0, 22, 1, 0, 0, 0, 0, 0, 0, 0, 0, 23, 1, 64, 66, 15, 0, 0,
    0, 0, 0, 24, 1, 42, 0, 0, 0, 0, 0, 0, 0, 25, 1, 0, 0, 0, 0, 0, 0, 0, 0, 26, 1, 0, 0, 0, 0, 0,
    0, 0, 0, 27, 1, 0, 0, 0, 0, 0, 0, 0, 0, 28, 1, 0, 0, 0, 0, 0, 0, 0, 0, 29, 1, 0, 0, 0, 0, 0, 0,
    0, 0, 30, 1, 0, 0, 0, 0, 0, 0, 0, 0, 31, 1, 0, 0, 0, 0, 0, 0, 0, 0, 32, 1, 0, 0, 0, 0, 0, 0, 0,
    0, 33, 1, 0, 0, 0, 0, 0, 0, 0, 0, 34, 1, 7, 0, 0, 0, 0, 0, 0, 0, 35, 1, 0, 0, 0, 0, 0, 0, 0, 0,
    36, 1, 0, 0, 0, 0, 0, 0, 0, 0, 37, 1, 0, 0, 0, 0, 0, 0, 0, 0, 38, 1, 0, 0, 0, 0, 0, 0, 0, 0,
    39, 1, 0, 0, 0, 0, 0, 0, 0, 0, 40, 1, 176, 173, 1, 0, 0, 0, 0, 0, 41, 1, 0, 226, 4, 0, 0, 0, 0,
    0, 42, 1, 80, 52, 3, 0, 0, 0, 0, 0, 43, 1, 240, 73, 2, 0, 0, 0, 0, 0, 44, 1, 176, 173, 1, 0, 0,
    0, 0, 0, 45, 1, 176, 173, 1, 0, 0, 0, 0, 0, 46, 0,
];
const SWING_VITALS: &[u8] = &[
    8, 9, 16, 1, 24, 2, 34, 23, 8, 3, 16, 1, 24, 2, 32, 1, 42, 13, 8, 22, 16, 150, 1, 24, 21, 32,
    55, 40, 100, 56, 1,
];
const SWING_FEEDBACK: &[u8] = &[
    8, 9, 16, 1, 24, 3, 34, 32, 8, 19, 16, 1, 24, 2, 32, 1, 42, 22, 10, 20, 8, 2, 16, 1, 58, 14,
    10, 6, 8, 4, 16, 22, 24, 14, 16, 15, 24, 1, 32, 8,
];

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[test]
fn combat_modifiers_and_swing_frames_reach_the_panel_vitals_and_feedback() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(peer_fixture::DEADLINE, replay()).await? })
        })?
        .join()
        .map_err(|_| "C03 replay thread panicked")?
}

async fn replay() -> TestResult {
    use wire::actor_spell::{self, ActorVitals};
    let before = ActorVitals {
        health: 1,
        max_health: 150,
        mana: 0,
        max_mana: 55,
        soul: 100,
        harmony: 0,
        serene: true,
        death_occurrence_id: None,
    };
    use wire::world_spatial_entities as spatial;
    let position = wire::world_spatial::ActorPosition {
        x: 2,
        y: 11,
        floor: 7,
    };
    let own = spatial::EntityRef {
        identity: [1; 16],
        generation: 1,
    };
    let world =
        spatial::encode_world_spatial_entities_snapshot(&spatial::WorldSpatialEntitiesSnapshot {
            content_generation: [17; 32],
            actor_position: position,
            own_identity: own.identity,
            entities: vec![spatial::WorldSpatialEntity {
                entity: own,
                position,
                kind: spatial::EntityKind::Player,
                detail: spatial::EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 0,
                    health_percent: 1,
                },
                display_name: None,
                motion: None,
            }],
        })
        .map_err(|error| format!("{error:?}"))?;
    let cooldowns = presentation::encode_actor_cooldowns(&presentation::ActorCooldowns {
        server_now_ms: 0,
        rtt_ms: None,
        entries: vec![],
    })
    .map_err(|error| format!("{error:?}"))?;
    let (session, mut peer) = peer_fixture::admit(
        &[
            spatial::CAPABILITY_WORLD_SPATIAL_ENTITIES,
            presentation::CAPABILITY_PRESENTATION_V1,
            199,
            actor_spell::CAPABILITY_ACTOR_LIVE_STATE_V1,
        ],
        &[
            wire::DomainSnapshot {
                domain_id: wire::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                revision: 1,
                snapshot_type: spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                payload: &world,
            },
            wire::DomainSnapshot {
                domain_id: actor_spell::STATE_DOMAIN_ACTOR_VITALS,
                revision: 1,
                snapshot_type: actor_spell::SNAPSHOT_TYPE_ACTOR_VITALS_V1,
                payload: INITIAL_VITALS,
            },
            wire::DomainSnapshot {
                domain_id: presentation::STATE_DOMAIN_WORLD_PRESENTATION,
                revision: 1,
                snapshot_type: presentation::SNAPSHOT_TYPE_WORLD_PRESENTATION_V1,
                payload: &[],
            },
            wire::DomainSnapshot {
                domain_id: presentation::STATE_DOMAIN_ACTOR_COOLDOWNS,
                revision: 1,
                snapshot_type: presentation::SNAPSHOT_TYPE_ACTOR_COOLDOWNS_V1,
                payload: &cooldowns,
            },
        ],
    )
    .await?;
    let (link, commands, outbox) = play_channel();
    let client = tokio::spawn(run_session(session, commands, outbox));
    while !link.cyclopedia_character_panel().selected || link.actor_vitals().is_none() {
        tokio::task::yield_now().await;
    }
    assert_eq!(link.actor_vitals(), Some(before));

    assert!(link.cyclopedia_character_request(Intent::SelectTab(CharacterTab::Offence)));
    let request = read_frame(&mut peer).await?;
    let command = wire::decode_wire_envelope(&request)?.client_command(1)?;
    assert_eq!((command.command_type, command.command_id), (388, 1));
    assert_eq!(
        wire::cyclopedia_character::decode_tab_request(command.payload)
            .map_err(|error| format!("{error:?}"))?
            .tab,
        CharacterTab::Offence
    );

    write_frame(&mut peer, OFFENCE_RESULT).await?;
    while link.cyclopedia_character_panel().pending {
        tokio::task::yield_now().await;
    }
    let text = panel_text(&link.cyclopedia_character_panel());
    for row in [
        "CriticalChance: 105.0000%",
        "CriticalDamage: 110.0000%",
        "LifeLeech: 50.0000%",
        "ManaLeech: 50.0000%",
        "PerfectShot1: 42",
    ] {
        assert!(
            text.lines().any(|line| line == row),
            "missing rendered row {row}"
        );
    }

    let after = ActorVitals {
        health: 22,
        mana: 21,
        ..before
    };
    write_frame(&mut peer, SWING_VITALS).await?;
    write_frame(&mut peer, SWING_FEEDBACK).await?;
    loop {
        match link.poll() {
            Some(PlayEvent::Pushed(pushed)) if !pushed.sounds.is_empty() => {
                let cues: Vec<_> = pushed
                    .sounds
                    .iter()
                    .map(|cue| (cue.id, cue.source, cue.ambient))
                    .collect();
                assert_eq!(
                    cues,
                    [
                        (15, PresentationSource::Own, false),
                        (8, PresentationSource::Own, false)
                    ]
                );
                break;
            }
            Some(PlayEvent::Ended(class)) => {
                return Err(format!("session ended before swing feedback: {class:?}").into());
            }
            _ => tokio::task::yield_now().await,
        }
    }
    assert_eq!(link.actor_vitals(), Some(after));
    let hud = oteryn_client_ui::spell_action_bar::vitals_text(link.actor_vitals().as_ref());
    assert!(hud.contains("22/150") && hud.contains("21/55"), "{hud}");

    drop(link);
    client.await?;
    Ok(())
}
