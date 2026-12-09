use oteryn_client::play::{PlayEvent, play_channel, run_session};
use oteryn_client_ui::cyclopedia_character::{Intent, panel_text};
use oteryn_session::test_support::wire;
use oteryn_session::{read_frame, write_frame};
use wire::cyclopedia_character::{
    CharacterTab, TabView,
    combat::{CombatStat, CombatStats},
};
use wire::presentation::{self, PresentationEvent, PresentationEventKind, PresentationSource};

#[path = "../src/features/0086-house-transfer/tests/refusal_peer.rs"]
mod peer_fixture;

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
        max_health: 100,
        mana: 0,
        max_mana: 80,
        soul: 0,
        harmony: 0,
        serene: false,
        death_occurrence_id: None,
    };
    let initial_vitals = actor_spell::encode_actor_vitals(&before).map_err(|e| format!("{e:?}"))?;
    let (session, mut peer) = peer_fixture::admit(
        &[
            presentation::CAPABILITY_PRESENTATION_V1,
            199,
            actor_spell::CAPABILITY_ACTOR_LIVE_STATE_V1,
        ],
        &[
            wire::DomainSnapshot {
                domain_id: actor_spell::STATE_DOMAIN_ACTOR_VITALS,
                revision: 1,
                snapshot_type: actor_spell::SNAPSHOT_TYPE_ACTOR_VITALS_V1,
                payload: &initial_vitals,
            },
            wire::DomainSnapshot {
                domain_id: presentation::STATE_DOMAIN_WORLD_PRESENTATION,
                revision: 1,
                snapshot_type: presentation::SNAPSHOT_TYPE_WORLD_PRESENTATION_V1,
                payload: &[],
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

    let mut values = CombatStats::new(CharacterTab::Offence, 1234, 2, 3)
        .map_err(|error| format!("{error:?}"))?;
    for (stat, value) in [
        (CombatStat::CriticalChance, 1_000_000),
        (CombatStat::CriticalDamage, 1_000_000),
        (CombatStat::LifeLeech, 500_000),
        (CombatStat::ManaLeech, 500_000),
        (CombatStat::PerfectShot1, 42),
    ] {
        values
            .set(stat, value)
            .map_err(|error| format!("{error:?}"))?;
    }
    let result = wire::encode_command_result(
        1,
        1,
        1,
        wire::CommandStatus::Accepted,
        &TabView::Combat(values)
            .encode()
            .map_err(|error| format!("{error:?}"))?,
    )?;
    write_frame(&mut peer, &result).await?;
    while link.cyclopedia_character_panel().pending {
        tokio::task::yield_now().await;
    }
    let text = panel_text(&link.cyclopedia_character_panel());
    for row in [
        "CriticalChance: 100.0000%",
        "CriticalDamage: 100.0000%",
        "LifeLeech: 50.0000%",
        "ManaLeech: 50.0000%",
        "PerfectShot1: 42",
    ] {
        assert!(
            text.lines().any(|line| line == row),
            "missing rendered row {row}"
        );
    }

    // Same two throwing cues asserted by the native server's snowball case.
    let events = [PresentationEvent {
        decision_ordinal: 1,
        emission_ordinal: 1,
        kind: PresentationEventKind::Sound {
            position: wire::world_spatial::ActorPosition {
                x: 100,
                y: 100,
                floor: 7,
            },
            source: PresentationSource::Own,
            cue_id: 15,
            secondary_cue_id: 8,
        },
    }];
    let after = ActorVitals {
        health: 22,
        mana: 21,
        ..before
    };
    let vitals = actor_spell::encode_actor_vitals(&after).map_err(|e| format!("{e:?}"))?;
    write_frame(
        &mut peer,
        &wire::encode_state_delta(
            1,
            2,
            actor_spell::STATE_DOMAIN_ACTOR_VITALS,
            1,
            2,
            actor_spell::DELTA_TYPE_ACTOR_VITALS_V1,
            &vitals,
        )?,
    )
    .await?;
    write_frame(
        &mut peer,
        &wire::encode_state_delta(
            1,
            3,
            presentation::STATE_DOMAIN_WORLD_PRESENTATION,
            1,
            2,
            presentation::DELTA_TYPE_WORLD_PRESENTATION_BATCH_V1,
            &presentation::encode_presentation_batch(&events)
                .map_err(|error| format!("{error:?}"))?,
        )?,
    )
    .await?;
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
    assert!(hud.contains("22/100") && hud.contains("21/80"), "{hud}");

    drop(link);
    client.await?;
    Ok(())
}
