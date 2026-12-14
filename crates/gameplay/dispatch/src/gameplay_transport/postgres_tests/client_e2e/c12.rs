use super::super::{TestResult, client_e2e_runtime as support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::spell::{ActionBar, SpellFeedback, cast_selected};
use oteryn_session::SessionEvent;
use std::num::NonZeroU32;

#[test]
fn client_e2e_c12_equipped_augment_shortens_the_visible_spell_cooldown() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::scenario_thread::run("client-e2e-c12", || super::scenario(false, true))?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED client_e2e_c12_equipped_augment_shortens_the_visible_spell_cooldown"
    );
    Ok(())
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    spell: NonZeroU32,
    cooldown_ms: u64,
) -> TestResult {
    support::play(owner, admitted, async move |mut client| {
        let before = *client
            .actor_vitals()
            .ok_or("initial augmented cast vitals")?;
        let mut feedback = SpellFeedback::default();
        cast_selected(&mut client, &mut feedback, spell, false).await?;
        assert_eq!(feedback.text(), Some("Spell cast"));
        let paid = *client.actor_vitals().ok_or("augmented cast vitals")?;
        assert_eq!(
            (paid.health, paid.mana),
            (before.max_health, before.mana - 20)
        );
        let mut bar = ActionBar::default();
        let update = client
            .take_events()
            .into_iter()
            .find_map(|event| match event {
                SessionEvent::ActorCooldowns(delta) => Some(delta.value),
                _ => None,
            })
            .ok_or("augmented cooldown event")?;
        bar.apply_cooldowns(&update);
        assert_eq!(
            bar.cooldown_at(false, spell.get(), update.received_at),
            (cooldown_ms, cooldown_ms)
        );
        cast_selected(&mut client, &mut feedback, spell, false).await?;
        assert_eq!(feedback.text(), Some("Spell is cooling down"));
        assert_eq!(client.actor_vitals(), Some(&paid));
        Ok(())
    })
    .await
}
