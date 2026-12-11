use super::super::add0023_cast_fixtures::{self, Case};
use super::{TestResult, support};
use oteryn_client_runtime::spell::{self, SpellFeedback};
use oteryn_protocol_oteryn::presentation::PresentationEventKind;
use oteryn_session::{
    AimedTarget, PresentationEvent, SessionEvent, SpellCastDisposition, SpellTargetPosition,
};
use std::time::Duration;

// content/presentations/bindings/spell-cues.json binds Flame Strike's impact sound to this id.
const FLAME_STRIKE_IMPACT_SOUND: u32 = 1089;

#[test]
fn client_e2e_add0023_committed_cast_plays_sound_and_refused_cast_has_no_cue() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    add0023_cast_fixtures::scenario(Case::Client, async |h, owner, admitted, index, _| {
        support::play_selected(owner, admitted, async |mut session| {
            let mut feedback = SpellFeedback::default();
            let before = session.actor_vitals().ok_or("caster vitals")?.mana;
            let aim = AimedTarget::Cursor(SpellTargetPosition {
                x: 2,
                y: 12,
                floor: 7,
            });
            let cast = spell::cast_aimed(&mut session, &mut feedback, index, aim)
                .await?
                .ok_or("cursor cast selected")?;
            assert_eq!(cast.disposition, SpellCastDisposition::Cast);
            assert_eq!(feedback.text(), Some("Spell cast"));
            let mut cues = Vec::<PresentationEvent>::new();
            let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
            while !cues.iter().any(|event| {
                matches!(
                    event.kind,
                    PresentationEventKind::Sound {
                        cue_id: FLAME_STRIKE_IMPACT_SOUND,
                        ..
                    }
                )
            }) {
                let remaining = deadline
                    .checked_duration_since(tokio::time::Instant::now())
                    .ok_or("timed out waiting for the cast sound")?;
                collect(session.wait_for_events(remaining).await?, &mut cues);
            }
            assert!(session.actor_vitals().ok_or("caster vitals")?.mana < before);
            let stored: Vec<i32> =
                sqlx::query_scalar("SELECT damage FROM game_character_pvp_harm ORDER BY ordinal")
                    .fetch_all(&h.pool)
                    .await?;
            assert!(matches!(stored.as_slice(), [damage] if *damage > 0));

            let refused = spell::cast_aimed(&mut session, &mut feedback, index, aim)
                .await?
                .ok_or("cursor cast selected")?;
            assert_eq!(refused.disposition, SpellCastDisposition::CoolingDown);
            assert_eq!(feedback.text(), Some("Spell is cooling down"));
            // A second refused command brackets any presentation refresh after the first.
            let barrier = spell::cast_aimed(&mut session, &mut feedback, index, aim)
                .await?
                .ok_or("cursor cast selected")?;
            assert_eq!(barrier.disposition, SpellCastDisposition::CoolingDown);
            let mut refused_cues = Vec::new();
            collect(session.take_events(), &mut refused_cues);
            assert!(
                refused_cues.is_empty(),
                "refused cast displayed {refused_cues:?}"
            );
            let after: Vec<i32> =
                sqlx::query_scalar("SELECT damage FROM game_character_pvp_harm ORDER BY ordinal")
                    .fetch_all(&h.pool)
                    .await?;
            assert_eq!(after, stored);
            Ok(())
        })
        .await
    })
}

fn collect(events: Vec<SessionEvent>, cues: &mut Vec<PresentationEvent>) {
    for event in events {
        if let SessionEvent::Presentation(batch) = event {
            cues.extend(batch.value);
        }
    }
}
