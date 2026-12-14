use super::*;

#[test]
fn s6_facing_default_spellbook_slot_one_preserves_explicit_aim() -> Result {
    use oteryn_protocol_oteryn::actor_spell_catalog::{
        SpellCatalogEntry, encode_catalog_for_session,
    };
    let (mut host, mut commands, outbox) = host()?;
    let spell = std::num::NonZeroU32::new(71).ok_or("spell")?;
    let entry = SpellCatalogEntry {
        cast_index: spell.get(),
        name: "Energy Wave".into(),
        words: "exevo vis hur".into(),
        level: 37,
        mana: 170,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: vec![],
        rune_item: None,
        needs_direction: Some(true),
        target_or_direction: None,
    };
    outbox.bevy_journal_catalogue(
        encode_catalog_for_session(std::slice::from_ref(&entry), true, false)
            .map_err(|error| format!("{error:?}"))?,
    )?;
    outbox.bevy_journal_spellbook_select();
    open_spells(&mut host);
    assert!(
        outbox
            .fixture_feature_command(commands.try_recv()?)
            .is_some()
    );
    let page = Page {
        page: 0,
        total: 1,
        entries: vec![DetailedSpell {
            spell: entry,
            vocations: 1,
            premium: false,
            magic_level: 0,
        }],
    };
    outbox.bevy_journal_spellbook_result(&result(page.encode().ok_or("page encoding")?));
    let key = Key {
        generation: host.generation(),
        tab: Tab::Spells,
    };
    let mut state = State {
        key: Some(key),
        selected_spell: Some(spell.get()),
        ..default()
    };
    for aim in [crate::play::SpellAim::Facing, crate::play::SpellAim::Target] {
        assert!(actions::perform(
            &mut host,
            &mut state,
            Action {
                key,
                kind: Kind::Assign(0)
            },
            &actions::Values::default()
        ));
        let link = &host.play.as_ref().ok_or("play")?.link;
        assert!(link.read_action_bar(|_, actions, _, _| matches!(
            actions.0.get(&0), Some(crate::play::BarAction::Spell { aim: saved, .. }) if *saved == aim
        )));
        link.cast_spell_slot(std::num::NonZeroU32::MIN);
        let PlayCommand::Combat(actual) = commands.try_recv()? else {
            return Err("slot cast missing".into());
        };
        let expected = oteryn_client_ui::spell_aim_mode::cast_command(aim.option(), spell, None)
            .ok_or("aim command")?;
        assert_eq!(actual, expected);
        assert!(link.bar_gesture(crate::play::BarGesture::Aim {
            slot: 0,
            aim: crate::play::SpellAim::Target
        }));
    }
    Ok(())
}
