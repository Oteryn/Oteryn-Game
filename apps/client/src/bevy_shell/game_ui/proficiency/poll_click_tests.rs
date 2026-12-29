//! A click during the periodic progress read acts once, after the reply.
use super::*;
use bevy::ui::InteractionDisabled;
use oteryn_client_runtime::weapon_proficiency::{
    ModificationOperation, ModificationRequest, ProficiencyPage, ProficiencyRow,
};
use std::num::NonZeroU32;

const CHOOSE: fn(Kind) -> bool = |kind| matches!(kind, Kind::Shape(Intent::ReshapeChoose));

/// When the player clicks, relative to the read.
#[derive(Clone, Copy, Debug, PartialEq)]
enum At {
    /// The window already shows that it waits.
    Reading,
    /// The read has begun after the last frame.
    Begun,
    /// The reply is in, but the window does not show it yet.
    Answered,
}

#[test]
fn a_click_during_the_periodic_progress_read_is_sent_once() -> Result {
    for at in [At::Reading, At::Begun, At::Answered] {
        let (mut app, mut commands, outbox) = app()?;
        outbox.bevy_proficiency_state_initialize();
        app.update();
        click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))?;
        assert_eq!(command(&outbox, &mut commands)?.kind, 732);
        reply(&outbox, 2, shaping_state(9)?);
        app.update();

        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .weapon_proficiency_tick(std::time::Instant::now() + std::time::Duration::from_secs(6));
        assert_eq!(command(&outbox, &mut commands)?.kind, 641);
        let progress = ProficiencyPage {
            offset: 0,
            total: 0,
            rows: Vec::new(),
        }
        .encode()
        .ok_or("progress encoding")?;
        if at != At::Begun {
            app.update();
        }
        let disabled = app
            .world_mut()
            .query::<(&Control, Option<&InteractionDisabled>)>()
            .iter(app.world())
            .find_map(|(control, disabled)| CHOOSE(control.kind).then_some(disabled.is_some()));
        assert_eq!(disabled, Some(false), "{at:?}");
        if at == At::Answered {
            reply(&outbox, 3, progress.clone());
        }
        click(&mut app, CHOOSE)?;
        click(&mut app, CHOOSE)?;
        assert!(commands.try_recv().is_err(), "{at:?}: sent too early");
        if at != At::Answered {
            app.update();
            assert!(commands.try_recv().is_err(), "{at:?}: sent too early");
            reply(&outbox, 3, progress);
        }
        app.update();

        let sent = command(&outbox, &mut commands)?;
        let request = ModificationRequest::decode(sent.kind, &sent.payload).ok_or("no change")?;
        assert_eq!(
            (request.slot, request.operation, request.expected_revision),
            (
                1,
                ModificationOperation::ReshapeChoose { choice: Some(0) },
                9
            ),
            "{at:?}"
        );
        app.update();
        assert!(commands.try_recv().is_err(), "{at:?}: sent twice");
    }
    Ok(())
}

/// The app with the second perk of the Sword's first level chosen but not applied.
fn drafted() -> std::result::Result<Fixture, Box<dyn std::error::Error>> {
    let (mut app, commands, outbox) = app()?;
    click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))?;
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Perk(0, 1)))?;
    app.update();
    Ok((app, commands, outbox))
}

#[test]
fn an_apply_during_the_progress_read_survives_new_experience_and_nothing_else() -> Result {
    let (mut app, mut commands, outbox) = drafted()?;
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .weapon_proficiency_tick(std::time::Instant::now() + std::time::Duration::from_secs(6));
    assert_eq!(command(&outbox, &mut commands)?.kind, 641);
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Apply))?;
    assert!(commands.try_recv().is_err(), "sent during the read");
    let progress = ProficiencyPage {
        offset: 0,
        total: 1,
        rows: vec![ProficiencyRow {
            definition: NonZeroU32::new(258).ok_or("definition")?,
            name: "Sword".into(),
            experience: 170,
            level: 1,
            selections: vec![Some(0), None],
        }],
    };
    reply(&outbox, 2, progress.encode().ok_or("progress encoding")?);
    app.update();
    let sent = command(&outbox, &mut commands)?;
    let request = SelectPerkRequest::decode(&sent.payload).ok_or("perk request")?;
    assert_eq!(
        (request.definition.get(), request.level, request.perk),
        (258, 0, Some(1))
    );

    // Another perk text means another build than the one the player reviewed.
    let (mut app, mut commands, outbox) = drafted()?;
    let mut page = catalogue(170);
    page.entries[0].levels[0].perks[1] = "Damage +3%".into();
    publish(&outbox, &page)?;
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Apply))?;
    assert!(commands.try_recv().is_err(), "a changed build was sent");
    app.update();
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text == "Server state changed; reset and review the draft again.")
    );
    Ok(())
}
