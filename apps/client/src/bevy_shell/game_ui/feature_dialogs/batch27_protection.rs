//! The death window names what protected the player, over a real session.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, visible_texts},
    },
};
use oteryn_session::{
    ActorVitals,
    death_protection::{
        CAPABILITY_DEATH_PROTECTION_V1, COMMAND_TYPE_DEATH_PROTECTION_QUERY, DeathProtection,
        DeathProtectionReply,
    },
    test_support::wire::{DomainSnapshot, actor_spell},
};
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};

const REFUSED: &str = "The server refused the death protection query.";

fn occurrence(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

/// The own vitals as `composed_admission/death.rs` of the dispatch sends them: the lethal ones
/// carry the number of the death.
fn vitals(health: u32, death: Option<u8>) -> TestResult<Vec<u8>> {
    let vitals = ActorVitals {
        health,
        max_health: 150,
        death_occurrence_id: death.map(occurrence),
        ..default()
    };
    Ok(actor_spell::encode_actor_vitals_delta(&vitals, true)
        .map_err(|error| format!("{error:?}"))?)
}

/// The committed receipt of this death, as the dispatch answers command 664.
fn receipt(death: u8, consumed: &str) -> Result<Answer, String> {
    DeathProtectionReply(Some(DeathProtection {
        occurrence: occurrence(death),
        consumed: vec![format!("oteryn:blessing.{consumed}")],
    }))
    .encode()
    .map(Answer::accept)
    .ok_or_else(|| "the receipt has no encoding".to_owned())
}

fn change(played: &mut Played, revision: u64, health: u32, death: Option<u8>) -> TestResult {
    let sent = played.push(
        actor_spell::STATE_DOMAIN_ACTOR_VITALS,
        revision,
        actor_spell::DELTA_TYPE_ACTOR_VITALS_V1,
        vitals(health, death)?,
    );
    sent.map_err(|error| {
        let end = Live::play(&played.client.app).map(|play| play.link.terminal_report());
        let owner = played.client.app.world().non_send::<HostOwner>();
        format!(
            "vitals from revision {revision}, {health} health: {error}; the end of play {end:?}, \
             status {:?}",
            owner.status
        )
        .into()
    })
}

/// The words of the open death window.
fn window(app: &mut App) -> Option<String> {
    let world = app.world_mut();
    let open = world
        .query_filtered::<&Node, With<DeathOverlay>>()
        .iter(world)
        .any(|node| node.display != Display::None);
    let text = world
        .query_filtered::<&Text, With<DeathText>>()
        .iter(world)
        .next()?;
    open.then(|| text.0.clone())
}

fn shows(played: &mut Played, part: &str) -> TestResult<String> {
    let mut last = None;
    played
        .client
        .wait(part, |app| {
            last = window(app);
            last.as_ref().is_some_and(|text| text.contains(part))
        })
        .map_err(|error| format!("{error}: {last:?}"))?;
    last.ok_or_else(|| "no death window".into())
}

/// Waits until the received details of the death have this part.
fn told(played: &mut Played, part: &str) -> TestResult<String> {
    let mut last = None;
    played
        .client
        .wait(part, |app| {
            last = Live::play(app).and_then(|play| play.view.death_modal_notice());
            last.as_ref().is_some_and(|text| text.contains(part))
        })
        .map_err(|error| format!("{error}: {last:?}"))?;
    last.ok_or_else(|| "no death details".into())
}

/// Three deaths: the item of the second one is named, the receipt of another death is not taken
/// for the first one, and a refusal is said.
#[test]
fn the_death_report_names_the_protection_that_this_death_used() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let alive = vitals(150, None)?;
            let died = Arc::new(AtomicU8::new(0));
            let last_death = Arc::clone(&died);
            let mut played = Played::new(
                size,
                &[
                    6,
                    CAPABILITY_DEATH_PROTECTION_V1,
                    actor_spell::CAPABILITY_DEATH_OCCURRENCE_V1,
                ],
                &[DomainSnapshot {
                    domain_id: actor_spell::STATE_DOMAIN_ACTOR_VITALS,
                    revision: 1,
                    snapshot_type: actor_spell::SNAPSHOT_TYPE_ACTOR_VITALS_V1,
                    payload: &alive,
                }],
                move |kind, _| {
                    if kind != COMMAND_TYPE_DEATH_PROTECTION_QUERY {
                        return Ok(Answer::reject(Vec::new()));
                    }
                    match last_death.load(Ordering::SeqCst) {
                        // The query of the login: this character has not died yet.
                        0 => Ok(Answer::accept(vec![0])),
                        1 => receipt(9, "spiritual_shielding"),
                        2 => receipt(2, "twist_of_fate"),
                        _ => Ok(Answer::reject(Vec::new())),
                    }
                },
            )?;
            assert!(played.sent(COMMAND_TYPE_DEATH_PROTECTION_QUERY)?.is_empty());

            for (death, expected) in [
                (1, "Protection details are unavailable for this death."),
                (2, "Death — consumed: Twist Of Fate"),
                (3, REFUSED),
            ] {
                died.store(death, Ordering::SeqCst);
                let revision = u64::from(death) * 2 - 1;
                change(&mut played, revision, 0, Some(death))?;
                shows(&mut played, "Alas! Brave adventurer")?;
                assert!(
                    played
                        .unread(COMMAND_TYPE_DEATH_PROTECTION_QUERY)
                        .is_empty(),
                    "the receipt is asked for after the respawn"
                );
                change(&mut played, revision + 1, 150, None)?;
                assert!(played.sent(COMMAND_TYPE_DEATH_PROTECTION_QUERY)?.is_empty());
                let text = told(&mut played, expected)?;
                assert_eq!(text.contains("Twist Of Fate"), death == 2, "{text}");
                assert!(!text.contains("Spiritual Shielding"), "{text}");
                shows(&mut played, "Alas! Brave adventurer")?;
                played.press_named("death.ok")?;
                played
                    .client
                    .wait("the closed death window", |app| window(app).is_none())?;
                if death > 1 {
                    played.reads(expected)?;
                }
                // The window also closes when play ends.
                let status = &played.client.app.world().non_send::<HostOwner>().status;
                assert!(Live::play(&played.client.app).is_some(), "{status}");
            }
        }
        Ok(())
    })
}

/// The server answers the query of the login with the receipt of a death of an earlier session.
/// The report panel stays away then, and it opens for the death that the player sees.
#[test]
fn the_report_of_an_earlier_session_does_not_open_at_the_login() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let alive = vitals(150, None)?;
            let died = Arc::new(AtomicU8::new(9));
            let last_death = Arc::clone(&died);
            let mut played = Played::new(
                size,
                &[
                    6,
                    CAPABILITY_DEATH_PROTECTION_V1,
                    actor_spell::CAPABILITY_DEATH_OCCURRENCE_V1,
                ],
                &[DomainSnapshot {
                    domain_id: actor_spell::STATE_DOMAIN_ACTOR_VITALS,
                    revision: 1,
                    snapshot_type: actor_spell::SNAPSHOT_TYPE_ACTOR_VITALS_V1,
                    payload: &alive,
                }],
                move |kind, _| {
                    if kind != COMMAND_TYPE_DEATH_PROTECTION_QUERY {
                        return Ok(Answer::reject(Vec::new()));
                    }
                    match last_death.load(Ordering::SeqCst) {
                        9 => receipt(9, "spiritual_shielding"),
                        death => receipt(death, "twist_of_fate"),
                    }
                },
            )?;
            assert!(played.sent(COMMAND_TYPE_DEATH_PROTECTION_QUERY)?.is_empty());
            played.wait("the receipt of the earlier death", |app| {
                Live::play(app)
                    .is_some_and(|play| play.view.hud_status().contains("Spiritual Shielding"))
            })?;
            for _ in 0..30 {
                played.client.app.update();
                let texts = visible_texts(&mut played.client.app);
                assert!(
                    !texts
                        .iter()
                        .any(|text| text.contains("Spiritual Shielding") || text == "Dismiss"),
                    "{texts:?}"
                );
            }

            died.store(1, Ordering::SeqCst);
            change(&mut played, 1, 0, Some(1))?;
            shows(&mut played, "Alas! Brave adventurer")?;
            change(&mut played, 2, 150, None)?;
            told(&mut played, "Twist Of Fate")?;
            played.press_named("death.ok")?;
            played.reads("Twist Of Fate")?;
            played.press_named("death_report.dismiss")?;
            played.wait("the dismissed report", |app| {
                !visible_texts(app)
                    .iter()
                    .any(|text| text.contains("Twist Of Fate"))
            })?;
        }
        Ok(())
    })
}
