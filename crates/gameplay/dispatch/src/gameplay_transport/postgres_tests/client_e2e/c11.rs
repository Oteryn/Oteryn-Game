use super::super::{TestResult, client_e2e_runtime as support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::spell::{SpellFeedback, cast_selected};
use std::num::NonZeroU32;

#[test]
fn client_e2e_c11_focus_serenity_fills_and_persists_the_harmony_display() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::client_focus(stringify!(
        client_e2e_c11_focus_serenity_fills_and_persists_the_harmony_display
    ))
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    spell: NonZeroU32,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("Focus Serenity caster")?;
    let session = admitted.game_session_id;
    support::play_selected(owner, admitted, async move |mut client| {
        let mut feedback = SpellFeedback::default();
        let before = *client.actor_vitals().ok_or("initial Harmony display")?;
        // Solo Monks are naturally Serene. The cast must start a forced period.
        assert_eq!((before.harmony, before.serene), (0, true));
        let starting_save_values = {
            let runtime = owner.runtime.lock().await;
            owner.states.spell_states.lock().await.monk_save_values(
                &runtime,
                actor,
                session,
                owner.owner_now(),
            )
        };
        assert_eq!(starting_save_values, Some((0, 0)));
        cast_selected(&mut client, &mut feedback, spell, false).await?;
        assert_eq!(feedback.text(), Some("Spell cast"));
        let after = *client.actor_vitals().ok_or("paid Harmony display")?;
        assert_eq!(
            (after.harmony, after.serene, after.mana),
            (5, true, before.mana - 500)
        );
        cast_selected(&mut client, &mut feedback, spell, false).await?;
        assert_eq!(feedback.text(), Some("Spell is cooling down"));
        assert_eq!(client.actor_vitals(), Some(&after));
        Ok(())
    })
    .await
}
