use super::*;

#[test]
fn self_origin_button_saves_only_on_supported_spells_and_worlds() -> TestResult {
    use crate::combat_input::{CombatCommand, PlayCommand};
    use crate::play::{BarAction, SettingsState, SpellAim, play_channel};
    use oteryn_session::spell_catalog::{SpellCatalogEntry, encode_catalog};

    let (mut app, _) = super::super::super::tests::fixture()?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("self-origin.json");
    let selected = SpellCatalogEntry {
        cast_index: 71,
        name: "Divine Barrage".into(),
        words: "exori dir san".into(),
        level: 1,
        mana: 1,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: vec![],
        rune_item: None,
        needs_direction: None,
        target_or_direction: None,
    };
    let payload = encode_catalog(&[
        selected.clone(),
        SpellCatalogEntry {
            cast_index: 72,
            name: "Light".into(),
            words: "utevo lux".into(),
            ..selected
        },
    ])
    .map_err(|error| format!("{error:?}"))?;
    let button = captioned(&mut app, SpellAim::SelfOrigin.option().label())?;
    app.world_mut().non_send_mut::<HostOwner>().settings = SettingsState::new(Some(path.clone()));

    for (selected, index, saved) in [(false, 71, false), (true, 72, false), (true, 71, true)] {
        let (link, mut commands, outbox) = play_channel();
        outbox.bevy_journal_catalogue(payload.clone())?;
        outbox.bevy_self_origin_fixture(selected);
        assert!(link.assign_spell_slot(0, Some(index)));
        let generation = {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            owner.play.as_mut().ok_or("play")?.link = link;
            owner.generation()
        };
        app.world_mut()
            .resource_mut::<EditorState>()
            .open(0, generation);
        app.update();
        app.world_mut().trigger(Activate { entity: button });
        assert_eq!(
            app.world().resource::<EditorState>().message,
            if saved {
                "Saved action assignment"
            } else {
                assign::REFUSED
            }
        );
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let owner = &mut *owner;
        let link = &owner.play.as_ref().ok_or("play")?.link;
        owner.settings.sync_bar_actions(link);
        link.cast_spell_slot(std::num::NonZeroU32::MIN);
        let index = index.try_into()?;
        let expected = if saved {
            CombatCommand::CastSelfOrigin(index)
        } else {
            CombatCommand::Cast(index)
        };
        assert_eq!(commands.try_recv()?, PlayCommand::Combat(expected));
        assert!(commands.try_recv().is_err());
    }

    let (restored, mut commands, outbox) = play_channel();
    outbox.bevy_journal_catalogue(payload)?;
    outbox.bevy_self_origin_fixture(true);
    let mut settings = SettingsState::new(Some(path));
    assert!(matches!(
        settings.preferences.bar_actions.0.get(&0),
        Some(BarAction::Spell {
            aim: SpellAim::SelfOrigin,
            ..
        })
    ));
    settings.sync_bar_actions(&restored);
    restored.cast_spell_slot(std::num::NonZeroU32::MIN);
    assert_eq!(
        commands.try_recv()?,
        PlayCommand::Combat(CombatCommand::CastSelfOrigin(71u32.try_into()?))
    );
    Ok(())
}
