use super::*;
use oteryn_client_ui::localization::{Language, with_language};

#[test]
fn proficiency_recovery_controls_render_in_german() -> Result {
    with_language(Language::De, || {
        let character = "german-recovery-controls";
        let (link, mut commands, outbox) = crate::play::PlayLink::admitted_play_channel(
            "01890a5d-ac96-774b-bcce-b302099a8058",
            character,
        );
        link.use_shared_frontend();
        outbox.bevy_proficiency_initialize();
        open(&link)?;
        assert_eq!(command(&outbox, &mut commands)?.kind, 660);
        let mut app = shell(link)?;
        app.update();
        let mut labels = texts(&mut app);
        publish(&outbox, &catalogue(150))?;
        app.update();
        click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))?;
        app.update();
        click(&mut app, |kind| matches!(kind, Kind::Perk(0, 1)))?;
        app.update();
        labels.extend(texts(&mut app));
        click(&mut app, |kind| matches!(kind, Kind::Close))?;
        app.update();
        labels.extend(texts(&mut app));

        outbox.bevy_proficiency_state_initialize();
        outbox
            .test_proficiency_set_recovery_guidance(character)
            .map_err(|error| error.to_string())?;
        app.update();
        labels.extend(texts(&mut app));
        assert!(
            labels
                .iter()
                .any(|text| text.contains("Melde dich ab und erneut an"))
        );
        let missing: Vec<_> = [
            "Warten auf den Server...",
            "Aktualisieren",
            "Schließen",
            "Entwurf anwenden",
            "Entwurf zurücksetzen",
            "Entwurf speichern und schließen",
            "Entwurf verwerfen und schließen",
            "Weiter bearbeiten",
            "Formung: Warte auf den bestätigten Platzstatus",
        ]
        .into_iter()
        .filter(|label| {
            !labels
                .iter()
                .any(|text| text.lines().any(|line| line == *label))
        })
        .collect();
        assert!(missing.is_empty(), "Missing German text: {missing:?}");
        Ok(())
    })
}
