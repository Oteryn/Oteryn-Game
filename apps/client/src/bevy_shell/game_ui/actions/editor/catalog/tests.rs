use super::*;

mod batch10_spell_parameter;

#[test]
fn named_catalogue_search_paging_and_activation_use_current_server_identity()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _) = super::super::super::tests::fixture()?;
    let (link, mut commands, outbox) = crate::play::play_channel();
    let entries: Vec<_> = (1..=13)
        .map(
            |cast_index| oteryn_session::spell_catalog::SpellCatalogEntry {
                cast_index,
                name: format!("Healing {cast_index}"),
                words: format!("exura {cast_index}"),
                level: 8,
                mana: 20,
                mana_percent: false,
                soul: 0,
                learned: true,
                available: true,
                cooldown_groups: vec![2],
                rune_item: None,
                needs_direction: None,
                target_or_direction: None,
            },
        )
        .collect();
    let payload = oteryn_session::spell_catalog::encode_catalog(&entries)
        .map_err(|error| format!("{error:?}"))?;
    crate::play::feature_0287_actor_spell_catalog::protocol::bevy_catalog_fixture(
        &outbox, payload,
    )?;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .link = link;
    let generation = app.world().non_send::<HostOwner>().generation();
    app.world_mut()
        .resource_mut::<EditorState>()
        .open(0, generation);
    app.update();
    assert_eq!(
        app.world_mut().query::<&Choice>().iter(app.world()).count(),
        12
    );
    let next = app
        .world_mut()
        .query::<(Entity, &Edit)>()
        .iter(app.world())
        .find_map(|(entity, edit)| matches!(edit, Edit::NextSpells).then_some(entity))
        .ok_or("next")?;
    app.world_mut().trigger(Activate { entity: next });
    app.update();
    assert_eq!(
        app.world_mut().query::<&Choice>().iter(app.world()).count(),
        1
    );
    let choice = app
        .world_mut()
        .query::<(Entity, &Choice)>()
        .iter(app.world())
        .find_map(|(entity, choice)| (choice.cast_index == 13).then_some(entity))
        .ok_or("last spell")?;
    app.world_mut().trigger(Activate { entity: choice });
    assert_eq!(
        app.world().resource::<EditorState>().message,
        "Assigned Healing 13"
    );
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .spell_slot_labels()[0]
            .contains("Healing 13")
    );
    assert!(
        commands.try_recv().is_err(),
        "assignment never casts a spell"
    );
    for (field, mut text) in app
        .world_mut()
        .query::<(&Field, &mut EditableText)>()
        .iter_mut(app.world_mut())
    {
        if field.0 == 0 {
            text.editor_mut().set_text("exura 7");
        }
    }
    app.update();
    assert_eq!(
        app.world_mut().query::<&Choice>().iter(app.world()).count(),
        1
    );
    assert_eq!(
        app.world_mut()
            .query::<&Choice>()
            .iter(app.world())
            .next()
            .ok_or("filtered")?
            .name,
        "Healing 7"
    );
    Ok(())
}

#[test]
fn stale_catalogue_choice_cannot_assign_unobserved_spell() -> Result<(), Box<dyn std::error::Error>>
{
    let (mut app, mut commands) = super::super::super::tests::fixture()?;
    let generation = app.world().non_send::<HostOwner>().generation();
    app.world_mut()
        .resource_mut::<EditorState>()
        .open(0, generation);
    app.update();
    let button = app
        .world_mut()
        .spawn(Choice {
            slot: 0,
            generation,
            cast_index: 71,
            name: "Unobserved spell".into(),
            words: "test".into(),
        })
        .observe(choose)
        .id();
    // Keep the stale choice inside the visible editor so the catalogue identity
    // check, rather than the modal perimeter, is the rejection exercised here.
    let root = app
        .world_mut()
        .query_filtered::<Entity, With<CatalogRoot>>()
        .iter(app.world())
        .next()
        .ok_or("catalogue root")?;
    app.world_mut().entity_mut(root).add_child(button);
    app.world_mut().trigger(Activate { entity: button });
    assert!(
        app.world()
            .resource::<EditorState>()
            .message
            .starts_with("Spell catalogue changed")
    );
    assert!(
        !app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .spell_slot_labels()[0]
            .contains("Unobserved spell")
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn assigned_incantation_parameters_follow_the_slot_display_setting()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _) = super::super::super::tests::fixture()?;
    let (link, _, outbox) = crate::play::play_channel();
    let spell = oteryn_session::spell_catalog::SpellCatalogEntry {
        cast_index: 71,
        name: "Find Person".into(),
        words: "exiva".into(),
        level: 8,
        mana: 20,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: vec![],
        rune_item: None,
        needs_direction: None,
        target_or_direction: None,
    };
    let plain = oteryn_session::spell_catalog::SpellCatalogEntry {
        cast_index: 72,
        name: "Light Healing".into(),
        words: "exura".into(),
        ..spell.clone()
    };
    crate::play::feature_0287_actor_spell_catalog::protocol::bevy_catalog_fixture(
        &outbox,
        oteryn_session::spell_catalog::encode_catalog(&[spell, plain])
            .map_err(|e| format!("{e:?}"))?,
    )?;
    assert!(link.assign_bar_action(
        0,
        BarAction::Text {
            text: "exiva \"Alice\"".into(),
            send_automatically: true
        }
    ));
    assert!(link.assign_bar_action(
        1,
        BarAction::Text {
            text: "exura Alice".into(),
            send_automatically: true,
        }
    ));
    assert!(link.spell_slot_labels()[1].contains("exura Alice"));
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .link = link;
    for show in [true, false] {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.settings.preferences.action_bar.show_spell_parameters = show;
        owner
            .settings
            .sync_local_preferences(&owner.play.as_ref().ok_or("play")?.link);
        app.update();
        let label = app
            .world_mut()
            .query::<(&super::super::super::SlotCaption, &Text)>()
            .iter(app.world())
            .find(|(s, _)| s.0 == 0)
            .ok_or("caption")?
            .1;
        assert_eq!(label.lines().any(|s| s == "Alice"), show);
    }
    Ok(())
}

#[test]
fn gap_0608_native_parameter_control_sends_the_typed_cast_on_activation()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::actor_spell_v2 as wire;

    let (mut app, _) = super::super::super::tests::fixture()?;
    let (link, mut commands, outbox) = crate::play::play_channel();
    let entry = oteryn_session::spell_catalog::SpellCatalogEntry {
        cast_index: 71,
        name: "Find Person".into(),
        words: "exiva".into(),
        level: 8,
        mana: 20,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: vec![],
        rune_item: None,
        needs_direction: None,
        target_or_direction: None,
    };
    crate::play::feature_0287_actor_spell_catalog::protocol::bevy_catalog_fixture(
        &outbox,
        oteryn_session::spell_catalog::encode_catalog(&[entry]).map_err(|e| format!("{e:?}"))?,
    )?;
    outbox.push(vec![oteryn_session::SessionEvent::SpellParametersSelected]);
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("active play")?
        .link = link;
    let generation = app.world().non_send::<HostOwner>().generation();
    app.world_mut()
        .resource_mut::<EditorState>()
        .open(0, generation);
    app.update();
    for (field, mut text) in app
        .world_mut()
        .query::<(&Field, &mut EditableText)>()
        .iter_mut(app.world_mut())
    {
        if field.0 == PARAMETER_FIELD {
            text.editor_mut().set_text("Alice Smith");
        }
    }
    let choice = app
        .world_mut()
        .query_filtered::<Entity, With<Choice>>()
        .iter(app.world())
        .next()
        .ok_or("catalogue choice")?;
    // The text widget queues the clear when the press moves the focus to the spell; a letter
    // that is still queued refuses the choice.
    for (edit, message) in [
        (
            bevy::text::TextEdit::Insert("a".into()),
            "Finish entering the parameter, then choose the spell.",
        ),
        (
            bevy::text::TextEdit::clear_ime_compose(),
            "Assigned Find Person",
        ),
    ] {
        for (field, mut text) in app
            .world_mut()
            .query::<(&Field, &mut EditableText)>()
            .iter_mut(app.world_mut())
        {
            if field.0 == PARAMETER_FIELD {
                text.pending_edits.clear();
                text.queue_edit(edit.clone());
            }
        }
        app.world_mut().trigger(Activate { entity: choice });
        assert_eq!(app.world().resource::<EditorState>().message, message);
    }
    assert!(commands.try_recv().is_err(), "assigning must not cast");
    app.world_mut().resource_mut::<EditorState>().selected = None;
    app.update();
    let slot = super::super::super::tests::slot(&mut app, 0)?;
    app.world_mut().trigger(Activate { entity: slot });
    let crate::combat_input::PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("expected parameter cast".into());
    };
    assert_eq!(
        command.capability,
        wire::CAPABILITY_ACTOR_SPELL_PARAMETERS_V2
    );
    assert_eq!(
        command.kind,
        wire::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2
    );
    let intent =
        wire::decode_parameter_spell_cast_intent(&command.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(intent.intent.spell.get(), 71);
    assert_eq!(intent.parameter.as_deref(), Some("Alice Smith"));
    let feedback = "Alice Smith is far to the north.";
    outbox.push(vec![oteryn_session::SessionEvent::ParameterSpellCast {
        result: wire::ParameterSpellCastResult {
            disposition: oteryn_session::SpellCastDisposition::Cast,
            feedback: Some(wire::PrivateSpellFeedback {
                text: feedback.into(),
                effect: wire::PrivateSpellEffect::MagicBlue,
            }),
            editor: None,
        },
        position: oteryn_session::ActorPosition {
            x: 100,
            y: 100,
            floor: 7,
        },
    }]);
    app.update();
    assert!(
        app.world_mut()
            .query_filtered::<&Text, With<super::super::super::ActionHint>>()
            .iter(app.world())
            .any(|text| text.0 == feedback)
    );
    Ok(())
}

#[test]
fn fresh_native_spell_assignment_uses_current_direction_classification()
-> Result<(), Box<dyn std::error::Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| exercise_native_spell_assignment().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "native spell scenario panicked")?
        .map_err(Into::into)
}

fn exercise_native_spell_assignment() -> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::{CombatCommand, PlayCommand, run_combat};
    use crate::play::feature_local_spell_action_bar::view::spell_wire_test::open_spell_peer;
    use oteryn_client_runtime::spell::SpellFeedback;
    use oteryn_session::spell_catalog::{
        STATE_DOMAIN_ACTOR_SPELL_CATALOG, SpellCatalogEntry, encode_catalog_for_session,
    };
    use oteryn_session::{SpellCastIntent, SpellTarget};

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;

    let (mut app, _) = super::super::super::tests::fixture()?;
    let (link, mut commands, outbox) = crate::play::play_channel();
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("active play")?
        .link = link;
    let generation = app.world().non_send::<HostOwner>().generation();

    for (index, name, words, direction, selected) in [
        (1, "Energy Wave", "exevo vis hur", Some(true), true),
        (
            2,
            "Great Energy Beam",
            "exevo gran vis lux",
            Some(true),
            true,
        ),
        (3, "Ethereal Spear", "exori con", Some(false), true),
        (4, "Energy Strike", "exori vis", Some(false), true),
        (5, "Energy Wave", "exevo vis hur", Some(true), false),
        (6, "Energy Wave", "exevo vis hur", None, true),
    ] {
        let entry = SpellCatalogEntry {
            cast_index: index,
            name: name.into(),
            words: words.into(),
            level: 1,
            mana: 1,
            mana_percent: false,
            soul: 0,
            learned: true,
            available: true,
            cooldown_groups: vec![],
            rune_item: None,
            needs_direction: direction,
            target_or_direction: None,
        };
        let payload = encode_catalog_for_session(&[entry], selected, false)
            .map_err(|error| format!("{error:?}"))?;
        let spell = index.try_into()?;
        let facing = selected && direction == Some(true);
        let (mut session, peer) = runtime
            .block_on(open_spell_peer(
                true,
                SpellCastIntent {
                    spell,
                    target: if facing {
                        SpellTarget::None
                    } else {
                        SpellTarget::AttackTarget
                    },
                    aim_at_target: !facing,
                },
                Some((payload, selected)),
            ))
            .map_err(|error| error.to_string())?;
        assert!(
            session
                .combat_state()
                .is_some_and(|combat| combat.target.is_some())
        );
        let catalog = session
            .gated_snapshot(STATE_DOMAIN_ACTOR_SPELL_CATALOG)
            .ok_or("admitted catalog")?;
        crate::play::feature_0287_actor_spell_catalog::protocol::bevy_catalog_fixture(
            &outbox,
            catalog.payload.clone(),
        )?;
        app.world_mut()
            .resource_mut::<EditorState>()
            .open(0, generation);
        app.update();
        let choice = app
            .world_mut()
            .query::<(Entity, &Choice)>()
            .iter(app.world())
            .find_map(|(entity, choice)| (choice.cast_index == index).then_some(entity))
            .ok_or("current catalog choice")?;
        app.world_mut().trigger(Activate { entity: choice });
        assert!(commands.try_recv().is_err(), "assignment must not cast");
        app.world_mut().resource_mut::<EditorState>().selected = None;
        app.update();
        let slot = super::super::super::tests::slot(&mut app, 0)?;
        app.world_mut().trigger(Activate { entity: slot });
        let expected = if facing {
            CombatCommand::CastFacing {
                spell,
                direction: None,
            }
        } else {
            CombatCommand::Cast(spell)
        };
        let PlayCommand::Combat(command) = commands.try_recv()? else {
            return Err("native action did not queue a cast".into());
        };
        assert_eq!(command, expected, "{name}");
        runtime
            .block_on(async {
                run_combat(&mut session, &mut SpellFeedback::default(), command).await?;
                peer.await??;
                Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
            })
            .map_err(|error| error.to_string())?;

        if facing {
            assert_saved_aims_and_multiaction(&mut app, index, name, words, generation)?;
        }
    }

    Ok(())
}

fn assert_saved_aims_and_multiaction(
    app: &mut App,
    index: u32,
    name: &str,
    words: &str,
    generation: u64,
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{PreferenceStore, SpellAim};

    let dir = tempfile::tempdir()?;
    app.world_mut()
        .resource_mut::<EditorState>()
        .open(0, generation);
    app.update();
    for (edit, aim) in [
        (Edit::AimTarget, SpellAim::Target),
        (Edit::AimFacing, SpellAim::Facing),
        (Edit::AimCursor, SpellAim::Cursor),
    ] {
        let control = app
            .world_mut()
            .query::<(Entity, &Edit)>()
            .iter(app.world())
            .find_map(|(entity, candidate)| (*candidate == edit).then_some(entity))
            .ok_or("aim editor control")?;
        app.world_mut().trigger(Activate { entity: control });
        app.update();
        let owner = &mut *app.world_mut().non_send_mut::<HostOwner>();
        owner
            .settings
            .sync_bar_actions(&owner.play.as_ref().ok_or("play")?.link);
        let path = dir.path().join(format!("{aim:?}.json"));
        PreferenceStore::export_to(&owner.settings.preferences, &path)?;
        let loaded = PreferenceStore::load(path)?;
        assert_eq!(
            loaded.preferences().bar_actions.0.get(&0),
            Some(&BarAction::Spell {
                name: name.into(),
                words: words.into(),
                aim,
            })
        );
    }

    let multi = super::super::tests::control(app, |edit| matches!(edit, Edit::Multi))?;
    app.world_mut().trigger(Activate { entity: multi });
    app.update();
    let choice = app
        .world_mut()
        .query::<(Entity, &Choice)>()
        .iter(app.world())
        .find_map(|(entity, choice)| (choice.cast_index == index).then_some(entity))
        .ok_or("multiaction spell choice")?;
    app.world_mut().trigger(Activate { entity: choice });
    assert!(matches!(
        app.world().resource::<EditorState>().multi.as_deref(),
        Some([BarAction::Spell {
            aim: SpellAim::Facing,
            ..
        }])
    ));
    app.world_mut().trigger(Activate { entity: multi });
    let owner = &mut *app.world_mut().non_send_mut::<HostOwner>();
    owner
        .settings
        .sync_bar_actions(&owner.play.as_ref().ok_or("play")?.link);
    assert_eq!(
        owner.settings.preferences.bar_actions.0.get(&0),
        Some(&BarAction::Multi {
            actions: vec![BarAction::Spell {
                name: name.into(),
                words: words.into(),
                aim: SpellAim::Facing,
            }]
        }),
    );
    Ok(())
}
