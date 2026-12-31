use super::*;
use crate::play::{BarAction, ItemUseMode, SpellAim};
use oteryn_client_runtime::{
    action_bar_cooldowns as wire,
    world_interaction::{Selection, Target},
};
use oteryn_session::spell_catalog::*;
use std::num::{NonZeroU32, NonZeroU64};
type Fixture = (
    crate::play::PlayLink,
    tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>,
    crate::play::Outbox,
    crate::play::PlayView,
    oteryn_session::ActorPosition,
);
fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
    let (link, commands, outbox) = play_channel();
    let view = view()?;
    outbox.bar_item_cooldowns_initialize(true);
    outbox.targeting_initialize(true);
    outbox.spell_catalog_initialize(
        true,
        Some(
            encode_catalog(&[SpellCatalogEntry {
                cast_index: 71,
                name: "Fallback".into(),
                words: "fallback".into(),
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
            }])
            .map_err(|e| format!("{e:?}"))?,
        ),
    )?;
    let definition = NonZeroU32::new(256).ok_or("definition")?;
    outbox.inventory_initialize(
        Some(oteryn_session::CharacterInventory {
            entries: vec![oteryn_session::ItemEntry {
                appearance_id: 0,
                handle: NonZeroU64::MIN,
                item_definition_ref: definition,
                count: NonZeroU32::MIN,
                sub_type: 0,
            }],
            ..Default::default()
        }),
        true,
    );
    let original = oteryn_session::ActorPosition {
        x: 100,
        y: 101,
        floor: 7,
    };
    assert!(link.assign_bar_action(
        0,
        BarAction::Multi {
            actions: vec![
                BarAction::Use {
                    definition,
                    sub_type: None,
                    mode: ItemUseMode::CursorPosition
                },
                BarAction::Spell {
                    name: "Fallback".into(),
                    words: "fallback".into(),
                    aim: SpellAim::Target
                }
            ]
        }
    ));
    crate::play::mailbox::lock(&link.mailbox).bar_actions.cursor = Some((
        Target::Position(original),
        Selection {
            position: original,
            binding: None,
        },
    ));
    Ok((link, commands, outbox, view, original))
}
fn result(
    remaining_ms: u64,
) -> Result<oteryn_session::GatedCommandResult, Box<dyn std::error::Error>> {
    Ok(oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: oteryn_session::CommandStatus::Accepted,
        payload: wire::encode_reply(&[wire::ItemCooldown {
            definition: 256,
            remaining_ms,
        }])
        .ok_or("reply")?,
    })
}

#[test]
fn multiaction_reads_real_item_exhaustion_before_one_queued_action()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox, mut view, original) = fixture()?;
    for remaining_ms in [500, 0] {
        crate::play::mailbox::lock(&link.mailbox).bar_actions.cursor = Some((
            Target::Position(original),
            Selection {
                position: original,
                binding: None,
            },
        ));
        view.cast(NonZeroU32::MIN);
        view.tick(&link).map_err(|_| "tick query")?;
        let crate::combat_input::PlayCommand::Feature(query) = commands.try_recv()? else {
            return Err("expected bounded item cooldown query before an action".into());
        };
        assert_eq!((query.capability, query.kind), (463, 6147));
        assert_eq!(wire::decode_query(&query.payload), Some(vec![256]));
        assert!(commands.try_recv().is_err());
        crate::play::mailbox::lock(&link.mailbox).bar_actions.cursor = None;
        outbox.bar_item_cooldowns_result(
            outbox.bar_action_scope(),
            &oteryn_session::GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: oteryn_session::CommandStatus::Accepted,
                payload: wire::encode_reply(&[wire::ItemCooldown {
                    definition: 256,
                    remaining_ms,
                }])
                .ok_or("reply")?,
            },
        );
        view.tick(&link).map_err(|_| "tick action")?;
        if remaining_ms > 0 {
            assert!(
                matches!(commands.try_recv()?,crate::combat_input::PlayCommand::Combat(crate::combat_input::CombatCommand::Cast(id)) if id.get()==71)
            );
        } else {
            assert!(
                matches!(commands.try_recv()?,crate::combat_input::PlayCommand::WorldContext(command) if command.target==Target::Position(original))
            );
        }
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn pending_item_read_cannot_execute_an_edited_assignment() -> Result<(), Box<dyn std::error::Error>>
{
    let (link, mut commands, outbox, mut view, _) = fixture()?;
    view.cast(NonZeroU32::MIN);
    view.tick(&link).map_err(|_| "query tick")?;
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::Feature(_)
    ));
    assert!(link.assign_bar_action(
        0,
        BarAction::Text {
            text: "changed".into(),
            send_automatically: true
        }
    ));
    outbox.bar_item_cooldowns_result(outbox.bar_action_scope(), &result(0)?);
    view.tick(&link).map_err(|_| "edited tick")?;
    assert!(commands.try_recv().is_err());
    assert!(!link.bar_activation_pending());
    Ok(())
}
#[test]
fn rejected_item_read_releases_the_real_input_queue_without_firing_an_alternative()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox, mut view, _) = fixture()?;
    view.cast(NonZeroU32::MIN);
    view.cast(NonZeroU32::new(2).ok_or("slot")?);
    view.tick(&link).map_err(|_| "query tick")?;
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::Feature(_)
    ));
    assert!(commands.try_recv().is_err());
    outbox.bar_item_cooldowns_result(
        outbox.bar_action_scope(),
        &oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Rejected,
            payload: vec![],
        },
    );
    view.tick(&link).map_err(|_| "refused tick")?;
    assert!(
        matches!(commands.try_recv()?,crate::combat_input::PlayCommand::Combat(crate::combat_input::CombatCommand::Cast(id)) if id.get()==2)
    );
    assert!(commands.try_recv().is_err());
    assert!(!link.bar_activation_pending());
    Ok(())
}
#[test]
fn item_query_reply_must_match_the_requested_definitions() -> Result<(), Box<dyn std::error::Error>>
{
    let (link, mut commands, outbox, mut view, _) = fixture()?;
    view.cast(NonZeroU32::MIN);
    view.tick(&link).map_err(|_| "query tick")?;
    let _ = commands.try_recv()?;
    let mut reply = result(0)?;
    reply.payload = wire::encode_reply(&[wire::ItemCooldown {
        definition: 257,
        remaining_ms: 0,
    }])
    .ok_or("mismatch")?;
    outbox.bar_item_cooldowns_result(outbox.bar_action_scope(), &reply);
    view.tick(&link).map_err(|_| "mismatch tick")?;
    assert!(commands.try_recv().is_err());
    assert!(!link.bar_activation_pending());
    Ok(())
}
#[test]
fn item_query_preserves_action_order_before_later_casts() -> Result<(), Box<dyn std::error::Error>>
{
    let (link, mut commands, outbox, mut view, original) = fixture()?;
    view.cast(NonZeroU32::MIN);
    view.cast(NonZeroU32::new(2).ok_or("slot")?);
    view.tick(&link).map_err(|_| "query tick")?;
    let _ = commands.try_recv()?;
    assert!(commands.try_recv().is_err());
    outbox.bar_item_cooldowns_result(outbox.bar_action_scope(), &result(0)?);
    view.tick(&link).map_err(|_| "action tick")?;
    assert!(
        matches!(commands.try_recv()?,crate::combat_input::PlayCommand::WorldContext(command) if command.target==Target::Position(original))
    );
    assert!(
        matches!(commands.try_recv()?,crate::combat_input::PlayCommand::Combat(crate::combat_input::CombatCommand::Cast(id)) if id.get()==2)
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn preview_item_read_never_casts_or_uses_an_item() -> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox, mut view, _) = fixture()?;
    view.tick(&link).map_err(|_| "preview tick")?;
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::Feature(_)
    ));
    outbox.bar_item_cooldowns_result(outbox.bar_action_scope(), &result(0)?);
    view.tick(&link).map_err(|_| "preview reply")?;
    assert!(commands.try_recv().is_err());
    assert!(!link.bar_activation_pending());
    Ok(())
}
#[test]
fn unselected_item_cooldown_capability_sends_no_item_or_spell()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox, mut view, _) = fixture()?;
    outbox.bar_item_cooldowns_initialize(false);
    view.cast(NonZeroU32::MIN);
    view.tick(&link).map_err(|_| "unselected tick")?;
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn activity_transition_cancels_pending_and_deferred_item_reads()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::activity_scope::*;
    let (link, mut commands, outbox, mut view, _) = fixture()?;
    view.tick(&link).map_err(|_| "tick")?;
    assert!(link.bar_item_read_pending());
    let action = crate::play::mailbox::lock(&link.mailbox)
        .bar_actions
        .saved
        .0[&0]
        .clone();
    assert!(link.assign_bar_action(1, action));
    let origin_scope = outbox.bar_action_scope();
    // A different activation waits behind the preview query.
    link.cast_spell_slot(NonZeroU32::new(2).ok_or("slot")?);
    assert!(link.bar_activation_pending());
    let mut id = [1; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    let mut successor = id;
    successor[15] = 2;
    let payload = encode_activity_scope(&ActivityScopeSnapshot {
        handoff: id,
        source_session: id,
        session: successor,
        scope: ActivityScope::Instance {
            world: id,
            instance: id,
        },
        scope_generation: 1,
        connection_generation: 1,
        lease_generation: 2,
        selection: vec![117, 463],
        requires_ack: false,
    })
    .map_err(|e| format!("{e:?}"))?;
    outbox.push(vec![SessionEvent::GatedSnapshotReplaced(AppliedDelta {
        server_sequence: 3,
        base_revision: 0,
        new_revision: 1,
        value: oteryn_session::GatedSnapshot {
            domain_id: STATE_DOMAIN_ACTIVITY_SCOPE,
            snapshot_type: 1,
            revision: 1,
            payload,
        },
    })]);
    assert_ne!(outbox.bar_action_scope(), origin_scope);
    assert!(outbox.death_command(&mut commands).is_err());
    assert!(!link.bar_item_read_pending());
    assert!(!link.bar_activation_pending());
    outbox.bar_item_cooldowns_result(outbox.bar_action_scope(), &result(0)?);
    assert!(
        crate::play::mailbox::lock(&link.mailbox)
            .bar_actions
            .item_cooldowns
            .is_empty()
    );
    view.tick(&link).map_err(|_| "scope tick")?;
    outbox.inventory_initialize(
        Some(oteryn_session::CharacterInventory {
            entries: vec![oteryn_session::ItemEntry {
                appearance_id: 0,
                handle: NonZeroU64::MIN,
                item_definition_ref: NonZeroU32::new(256).ok_or("definition")?,
                count: NonZeroU32::MIN,
                sub_type: 0,
            }],
            ..Default::default()
        }),
        true,
    );
    link.pump_bar_item_cooldowns(true);
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::Feature(_)
    ));
    outbox.bar_item_cooldowns_result(origin_scope, &result(0)?);
    assert!(
        crate::play::mailbox::lock(&link.mailbox)
            .bar_actions
            .item_cooldowns
            .is_empty()
    );
    assert!(
        !crate::play::mailbox::lock(&link.mailbox)
            .bar_actions
            .item_cooldown_read
            .as_ref()
            .ok_or("read")?
            .ready
    );
    outbox.bar_item_cooldowns_result(outbox.bar_action_scope(), &result(0)?);
    link.pump_bar_item_cooldowns(false);
    view.logout(&link);
    view.tick(&link).map_err(|_| "tick")?;
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::Logout
    ));
    Ok(())
}

#[test]
fn item_cooldown_result_selects_the_spell_fallback() -> Result<(), Box<dyn std::error::Error>> {
    // audit row L13-294
    let (link, mut commands, outbox, mut view, _) = fixture()?;
    view.cast(NonZeroU32::MIN);
    view.tick(&link).map_err(|_| "bar query")?;
    let crate::combat_input::PlayCommand::Feature(first_query) = commands.try_recv()? else {
        return Err("missing action-bar cooldown query".into());
    };
    assert_eq!(wire::decode_query(&first_query.payload), Some(vec![256]));
    outbox.bar_item_cooldowns_result(outbox.bar_action_scope(), &result(750)?);
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        let (received, remaining_ms) = mailbox
            .bar_actions
            .item_cooldowns
            .get_mut(&256)
            .ok_or("cooldown reply")?;
        assert_eq!(*remaining_ms, 750);
        *received = received
            .checked_add(std::time::Duration::from_secs(31_536_000))
            .ok_or("fixed cooldown receipt")?;
    }
    view.tick(&link).map_err(|_| "bar cooldown")?;
    assert!(matches!(commands.try_recv()?,
        crate::combat_input::PlayCommand::Combat(crate::combat_input::CombatCommand::Cast(id)) if id.get() == 71
    ));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn item_cooldown_refusal_and_malformed_reply_reach_action_bar_hint()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::CommandStatus;

    for (status, expected) in [
        (
            CommandStatus::Rejected,
            "Item cooldown query was refused. No action sent.",
        ),
        (
            CommandStatus::Accepted,
            "Invalid item cooldown reply. No action sent.",
        ),
    ] {
        let (link, mut commands, outbox, mut view, _) = fixture()?;
        view.cast(NonZeroU32::MIN);
        view.tick(&link).map_err(|_| "query tick")?;
        assert!(matches!(
            commands.try_recv()?,
            crate::combat_input::PlayCommand::Feature(_)
        ));
        let mut reply = result(0)?;
        reply.status = status;
        reply.payload.clear();
        outbox.bar_item_cooldowns_result(outbox.bar_action_scope(), &reply);
        assert_eq!(link.spell_parameter_feedback().as_deref(), Some(expected));
        view.tick(&link).map_err(|_| "result tick")?;
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn logout_discards_multiaction_cooldown_activation() -> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;

    let (link, mut commands, outbox, mut view, _) = fixture()?;
    view.cast(NonZeroU32::MIN);
    view.tick(&link).map_err(|_| "cooldown query tick")?;
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(query) if query.kind == 6147));

    view.logout(&link);
    outbox.bar_item_cooldowns_result(outbox.bar_action_scope(), &result(0)?);
    view.tick(&link).map_err(|_| "logout tick")?;
    let sent: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
    assert_eq!(sent, [PlayCommand::Logout]);
    Ok(())
}

#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub fn bevy_logout_cooldown_fixture(&self) {
        self.bar_item_cooldowns_initialize(true);
        self.targeting_initialize(true);
        self.inventory_initialize(
            Some(oteryn_session::CharacterInventory {
                entries: vec![oteryn_session::ItemEntry {
                    handle: NonZeroU64::MIN,
                    item_definition_ref: NonZeroU32::new(256).unwrap_or(NonZeroU32::MIN),
                    appearance_id: 0,
                    count: NonZeroU32::MIN,
                    sub_type: 0,
                }],
                ..Default::default()
            }),
            true,
        );
    }

    pub fn bevy_logout_cooldown_reply(&self) -> Result<(), Box<dyn std::error::Error>> {
        self.bar_item_cooldowns_result(self.bar_action_scope(), &result(0)?);
        Ok(())
    }
}

#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub fn bevy_logout_spell_fixture(
        &self,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let entries = ["First", "Second"]
            .into_iter()
            .enumerate()
            .map(|(index, name)| SpellCatalogEntry {
                cast_index: 71 + index as u32,
                name: name.into(),
                words: name.to_ascii_lowercase(),
                level: 1,
                mana: 0,
                mana_percent: false,
                soul: 0,
                learned: true,
                available: true,
                cooldown_groups: vec![],
                rune_item: None,
                needs_direction: None,
                target_or_direction: None,
            })
            .collect::<Vec<_>>();
        self.spell_catalog_initialize(
            true,
            Some(encode_catalog(&entries).map_err(|error| format!("{error:?}"))?),
        )?;
        Ok(())
    }
}

#[test]
fn a_second_multiaction_press_runs_after_the_first_cooldown_read()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox, mut view, original) = fixture()?;
    let action = crate::play::mailbox::lock(&link.mailbox)
        .bar_actions
        .saved
        .0
        .get(&0)
        .cloned()
        .ok_or("action")?;
    assert!(link.assign_bar_action(1, action));
    crate::play::mailbox::lock(&link.mailbox).bar_actions.cursor = Some((
        Target::Position(original),
        Selection {
            position: original,
            binding: None,
        },
    ));
    link.cast_spell_slot(NonZeroU32::MIN);
    link.cast_spell_slot(NonZeroU32::new(2).ok_or("slot")?);
    let mut fired = 0;
    for _ in 0..6 {
        while let Ok(command) = commands.try_recv() {
            match command {
                crate::combat_input::PlayCommand::Feature(_) => {
                    outbox.bar_item_cooldowns_result(outbox.bar_action_scope(), &result(500)?);
                }
                _ => fired += 1,
            }
        }
        view.tick(&link).map_err(|_| "tick")?;
    }
    assert_eq!(fired, 2);
    Ok(())
}

#[test]
fn auto_insert_does_not_add_a_spell_the_editor_already_assigned()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, _, _, _, _) = fixture()?;
    assert!(link.assign_bar_action(
        1,
        BarAction::Spell {
            name: "Fallback".into(),
            words: "fallback".into(),
            aim: SpellAim::Target,
        }
    ));
    crate::play::mailbox::lock(&link.mailbox)
        .local_preferences
        .action_bar
        .auto_insert = true;
    link.spell_slot_labels();
    let fields = crate::play::mailbox::lock(&link.mailbox)
        .spell_bar
        .bar
        .fields();
    assert!(!fields.iter().any(|field| field == "71"));
    Ok(())
}

#[test]
fn an_item_slot_counts_carried_stacks_and_not_ground_containers()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::container_tree::{ContainerView, ContainerViews};
    let (link, _, outbox, _, _) = fixture()?;
    let definition = NonZeroU32::new(256).ok_or("definition")?;
    let stack = |handle: u64, count: u32| -> Result<_, Box<dyn std::error::Error>> {
        Ok(oteryn_session::ItemEntry {
            appearance_id: 0,
            handle: handle.try_into()?,
            item_definition_ref: definition,
            count: count.try_into()?,
            sub_type: 0,
        })
    };
    outbox.inventory_initialize(
        Some(oteryn_session::CharacterInventory {
            entries: vec![stack(1, 100)?, stack(2, 3)?],
            ..Default::default()
        }),
        true,
    );
    crate::play::mailbox::lock(&link.mailbox).containers.views = Some(ContainerViews {
        views: vec![ContainerView {
            view_id: 0,
            container_handle: 50.try_into()?,
            parent_handle: None,
            capacity: 8,
            entries: vec![stack(51, 7)?],
            browse: None,
        }],
    });
    assert!(link.assign_bar_action(
        1,
        BarAction::Use {
            definition,
            sub_type: None,
            mode: ItemUseMode::Use,
        }
    ));
    let labels = link.spell_slot_labels();
    assert!(labels[1].contains("Visible: 103"), "{}", labels[1]);
    #[cfg(bevy_shell)]
    assert_eq!(
        link.slot_items()
            .iter()
            .find(|(slot, _)| *slot == 1)
            .map(|(_, item)| item.count.get()),
        Some(103)
    );
    Ok(())
}

#[test]
fn a_plain_bound_parameter_spell_is_sent_with_the_parameter_command()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    let mut view = view()?;
    outbox.spell_catalog_initialize(
        true,
        Some(
            encode_catalog(&[SpellCatalogEntry {
                cast_index: 71,
                name: "Heal Friend".into(),
                words: "aleta sio".into(),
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
            }])
            .map_err(|e| format!("{e:?}"))?,
        ),
    )?;
    crate::play::mailbox::lock(&link.mailbox)
        .bar_actions
        .parameters_selected = true;
    assert!(link.spell_bar_bind(&["71".into(), "".into(), "".into(), "".into()]));
    view.cast(NonZeroU32::MIN);
    view.tick(&link).map_err(|_| "tick")?;
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::Feature(_)
    ));
    Ok(())
}

#[test]
fn every_quick_press_runs_in_its_order_although_the_bar_scrolls()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::{CombatCommand, PlayCommand};
    let (link, mut commands, outbox, mut view, original) = fixture()?;
    let action = crate::play::mailbox::lock(&link.mailbox)
        .bar_actions
        .saved
        .0
        .get(&0)
        .cloned()
        .ok_or("action")?;
    assert!(link.assign_bar_action(1, action.clone()));
    assert!(link.assign_bar_action(2, action));
    assert!(link.assign_bar_action(
        3,
        BarAction::Spell {
            name: "Fallback".into(),
            words: "fallback".into(),
            aim: SpellAim::Target,
        }
    ));
    let mut fields = vec![String::new(); 12];
    fields[4] = "72".into();
    assert!(link.spell_bar_bind(&fields));
    crate::play::mailbox::lock(&link.mailbox).bar_actions.cursor = Some((
        Target::Position(original),
        Selection {
            position: original,
            binding: None,
        },
    ));
    for slot in 1..=5 {
        link.cast_spell_slot(NonZeroU32::new(slot).ok_or("slot")?);
    }
    assert!(link.bar_gesture(crate::play::BarGesture::Scroll { bar: 0, by: 1 }));
    let mut cast = Vec::new();
    for _ in 0..10 {
        while let Ok(command) = commands.try_recv() {
            match command {
                PlayCommand::Feature(query) if query.kind == 6147 => {
                    outbox.bar_item_cooldowns_result(outbox.bar_action_scope(), &result(500)?);
                }
                PlayCommand::Combat(CombatCommand::Cast(spell)) => cast.push(spell.get()),
                other => return Err(format!("unexpected {other:?}").into()),
            }
        }
        view.tick(&link).map_err(|_| "tick")?;
    }
    assert_eq!(cast, [71, 71, 71, 71, 72]);
    Ok(())
}

#[test]
fn a_refused_preview_read_keeps_the_press_that_waits_behind_it()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    let (link, mut commands, outbox, mut view, _) = fixture()?;
    view.tick(&link).map_err(|_| "preview tick")?;
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(_)));
    let action = crate::play::mailbox::lock(&link.mailbox)
        .bar_actions
        .saved
        .0
        .get(&0)
        .cloned()
        .ok_or("action")?;
    assert!(link.assign_bar_action(1, action));
    link.cast_spell_slot(NonZeroU32::new(2).ok_or("slot")?);
    let mut refused = result(0)?;
    refused.status = oteryn_session::CommandStatus::Rejected;
    refused.payload.clear();
    outbox.bar_item_cooldowns_result(outbox.bar_action_scope(), &refused);
    view.tick(&link).map_err(|_| "refused tick")?;
    assert!(
        matches!(commands.try_recv()?, PlayCommand::Feature(query) if query.kind == 6147),
        "the press lost its own question"
    );
    outbox.bar_item_cooldowns_result(outbox.bar_action_scope(), &result(500)?);
    view.tick(&link).map_err(|_| "answer tick")?;
    assert!(matches!(commands.try_recv()?, PlayCommand::Combat(_)));
    Ok(())
}

#[test]
fn only_what_the_character_carries_can_be_equipped_by_a_key()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::feature_local_spell_action_bar::view::carried_in;
    use oteryn_session::container_tree::{ContainerView, ContainerViews};
    let item = |handle: u64, definition: u32| -> Result<_, Box<dyn std::error::Error>> {
        Ok(oteryn_session::ItemEntry {
            appearance_id: 0,
            handle: handle.try_into()?,
            item_definition_ref: definition.try_into()?,
            count: NonZeroU32::MIN,
            sub_type: 0,
        })
    };
    let view = |view_id, container: u64, entries| -> Result<_, Box<dyn std::error::Error>> {
        Ok(ContainerView {
            view_id,
            container_handle: container.try_into()?,
            parent_handle: None,
            capacity: 8,
            entries,
            browse: None,
        })
    };
    let inventory = oteryn_session::CharacterInventory {
        entries: vec![item(1, 100)?],
        ..Default::default()
    };
    let views = ContainerViews {
        views: vec![
            view(0, 50, vec![item(51, 300)?])?,
            view(1, 1, vec![item(2, 200)?])?,
        ],
    };
    let carried: Vec<_> = carried_in(&inventory, Some(&views))
        .iter()
        .map(|item| item.item_definition_ref.get())
        .collect();
    assert_eq!(
        carried,
        [100, 200],
        "the corpse on the ground is not carried"
    );
    Ok(())
}

#[test]
fn an_assigned_parameter_spell_is_cast_and_not_told_to_the_open_conversation()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_ui::chat::ChannelTab;
    let (link, mut commands, outbox) = play_channel();
    outbox.spell_catalog_initialize(
        true,
        Some(
            encode_catalog(&[SpellCatalogEntry {
                cast_index: 71,
                name: "Find Person".into(),
                words: "exiva".into(),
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
            }])
            .map_err(|e| format!("{e:?}"))?,
        ),
    )?;
    let bob = Some(ChannelTab::Conversation("Bob".into()));
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.bar_actions.parameters_selected = true;
        mailbox.chat.console.current.clone_from(&bob);
    }
    assert!(link.assign_bar_action(
        0,
        BarAction::ParameterSpell {
            text: "exiva \"Alice\"".into(),
        }
    ));
    link.cast_spell_slot(NonZeroU32::MIN);
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::Feature(_)
    ));
    assert!(commands.try_recv().is_err());
    assert_eq!(
        crate::play::mailbox::lock(&link.mailbox)
            .chat
            .console
            .current,
        bob
    );
    Ok(())
}

#[path = "waiting_presses.rs"]
mod waiting_presses;
