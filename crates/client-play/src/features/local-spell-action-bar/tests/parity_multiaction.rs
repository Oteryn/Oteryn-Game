use super::*;
use crate::{
    combat_input::{CombatCommand, CombatReport, PlayCommand},
    play::{Outbox, Stepper},
};
use oteryn_session::{
    LogoutResult, SessionError, SpellCastDisposition, StepDirection, StepOutcome,
};

pub(super) fn run_spell_multiaction(
    outbox: &Outbox,
    first: PlayCommand,
    replies: &[(u32, SpellCastDisposition)],
) -> Result<(), Box<dyn std::error::Error>> {
    let mut session = CastReplies(replies.iter().copied().collect());
    oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
        let mut next = Some(first);
        while let Some(command) = next.take() {
            match command {
                PlayCommand::BarCast(command, fallback) => {
                    next = outbox
                        .bar_cast_run(&mut session, command, *fallback)
                        .await?
                        .and_then(|fallback| outbox.resume_bar_cast(fallback));
                }
                command => outbox.battle_run(&mut session, command).await?,
            }
        }
        Ok::<(), SessionError>(())
    })??;
    assert!(
        session.0.is_empty(),
        "Unconsumed cast replies: {:?}",
        session.0
    );
    Ok(())
}

struct CastReplies(std::collections::VecDeque<(u32, SpellCastDisposition)>);

impl Stepper for CastReplies {
    async fn combat(&mut self, command: CombatCommand) -> Result<CombatReport, SessionError> {
        let (index, disposition) = self.0.pop_front().ok_or(SessionError::SessionUnusable)?;
        assert!(
            matches!(command, CombatCommand::Cast(spell) if spell.get() == index),
            "Expected cast {index}, got {command:?}"
        );
        Ok(CombatReport::Cast(disposition))
    }

    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn serve(&mut self, _: std::time::Duration) -> Result<(), SessionError> {
        Err(SessionError::SessionUnusable)
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        Vec::new()
    }
}

const RUNE_DEFINITION: u32 = 18939;
const RUNE_SOURCE_ID: u32 = 3155;
const OTHER_ITEM_DEFINITION: u32 = 256;

type RuneFixture = (
    crate::play::PlayLink,
    tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    Outbox,
    crate::play::PlayView,
);

fn rune_fixture(other_item: bool) -> Result<RuneFixture, Box<dyn std::error::Error>> {
    use crate::play::{BarAction, ItemUseMode, SpellAim};
    use oteryn_client_runtime::world_interaction::{Selection, Target};
    use oteryn_session::spell_catalog::*;
    use std::num::{NonZeroU32, NonZeroU64};
    let (link, commands, outbox) = play_channel();
    let view = view()?;
    let definition = NonZeroU32::try_from(RUNE_DEFINITION)?;
    let entries = [
        SpellCatalogEntry {
            cast_index: 71,
            name: "Rune".into(),
            words: String::new(),
            level: 1,
            mana: 1,
            mana_percent: false,
            soul: 0,
            learned: true,
            available: true,
            cooldown_groups: vec![2],
            rune_item: Some(RUNE_SOURCE_ID),
            needs_direction: None,
            target_or_direction: None,
        },
        SpellCatalogEntry {
            cast_index: 72,
            name: "Spell".into(),
            words: "spell".into(),
            level: 1,
            mana: 1,
            mana_percent: false,
            soul: 0,
            learned: true,
            available: true,
            cooldown_groups: vec![1],
            rune_item: None,
            needs_direction: None,
            target_or_direction: None,
        },
    ];
    outbox.spell_catalog_initialize(
        true,
        Some(encode_catalog(&entries).map_err(|e| format!("{e:?}"))?),
    )?;
    outbox.targeting_initialize(true);
    let other_definition = NonZeroU32::try_from(OTHER_ITEM_DEFINITION)?;
    let mut items = vec![oteryn_session::ItemEntry {
        appearance_id: 0,
        handle: NonZeroU64::MIN,
        item_definition_ref: definition,
        count: NonZeroU32::MIN,
        sub_type: 0,
    }];
    if other_item {
        items.push(oteryn_session::ItemEntry {
            appearance_id: 0,
            handle: NonZeroU64::try_from(2)?,
            item_definition_ref: other_definition,
            count: NonZeroU32::MIN,
            sub_type: 0,
        });
    }
    outbox.inventory_initialize(
        Some(oteryn_session::CharacterInventory {
            entries: items,
            ..Default::default()
        }),
        true,
    );
    let position = oteryn_session::ActorPosition {
        x: 100,
        y: 101,
        floor: 7,
    };
    crate::play::mailbox::lock(&link.mailbox).bar_actions.cursor = Some((
        Target::Position(position),
        Selection {
            position,
            binding: None,
        },
    ));
    let rune = BarAction::Use {
        definition,
        sub_type: None,
        mode: ItemUseMode::CursorPosition,
    };
    let mut actions = vec![
        rune.clone(),
        BarAction::Spell {
            name: "Spell".into(),
            words: "spell".into(),
            aim: SpellAim::Target,
        },
    ];
    if other_item {
        actions.push(BarAction::Use {
            definition: other_definition,
            sub_type: None,
            mode: ItemUseMode::CursorPosition,
        });
    }
    assert!(link.assign_bar_action(0, BarAction::Multi { actions }));
    assert!(link.assign_bar_action(1, rune));
    assert!(link.assign_spell_slot(2, Some(71)));
    Ok((link, commands, outbox, view))
}

fn rune_cooldown(outbox: &Outbox, blocked: bool) -> std::time::Instant {
    use oteryn_session::{ActorCooldown, ActorCooldownKind, ActorCooldowns};
    let now = std::time::Instant::now();
    outbox.push(vec![SessionEvent::ActorCooldowns(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: oteryn_session::ActorCooldownUpdate {
            value: ActorCooldowns {
                server_now_ms: 100,
                rtt_ms: None,
                entries: if blocked {
                    vec![ActorCooldown {
                        kind: ActorCooldownKind::Group,
                        id: 2,
                        expires_at_ms: 60100,
                    }]
                } else {
                    vec![]
                },
            },
            received_at: now,
            snapshot: true,
        },
    })]);
    now
}

fn on_rune_scenario_stack(
    test: fn() -> Result<(), Box<dyn std::error::Error>>,
) -> Result<(), Box<dyn std::error::Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || test().map_err(|err| err.to_string()))?
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
    Ok(())
}

#[test]
fn multiaction_skips_rune_group_cooldown_then_uses_live_item_handle()
-> Result<(), Box<dyn std::error::Error>> {
    on_rune_scenario_stack(|| {
        use oteryn_client_runtime::world_interaction::Action;
        use std::num::{NonZeroU32, NonZeroU64};

        let (link, mut commands, outbox, mut view) = rune_fixture(false)?;
        outbox.bar_item_cooldowns_initialize(false);
        for blocked in [true, false] {
            rune_cooldown(&outbox, blocked);
            view.cast(NonZeroU32::MIN);
            view.tick(&link).map_err(|_| "tick")?;
            let queued = commands.try_recv();
            if blocked {
                assert!(
                    matches!(queued, Ok(PlayCommand::Combat(CombatCommand::Cast(index))) if index.get() == 72),
                    "a cooling rune must fall through to spell 72 with capability 463 unselected"
                );
            } else {
                assert!(
                    matches!(queued, Ok(PlayCommand::WorldContext(cmd)) if cmd.action == Action::UseOn(NonZeroU64::MIN)),
                    "a ready rune must use its live handle with capability 463 unselected"
                );
            }
            assert!(commands.try_recv().is_err());
        }
        Ok(())
    })
}

#[test]
fn multiaction_item_cooldown_payload_excludes_rune_definition()
-> Result<(), Box<dyn std::error::Error>> {
    on_rune_scenario_stack(|| {
        let (link, mut commands, outbox, mut view) = rune_fixture(true)?;
        outbox.bar_item_cooldowns_initialize(true);
        view.cast(std::num::NonZeroU32::MIN);
        view.tick(&link).map_err(|_| "tick")?;
        let PlayCommand::Feature(query) = commands.try_recv()? else {
            return Err("expected an item cooldown query".into());
        };
        assert_eq!((query.capability, query.kind), (463, 6147));
        assert_eq!(
            oteryn_client_runtime::action_bar_cooldowns::decode_query(&query.payload),
            Some(vec![OTHER_ITEM_DEFINITION])
        );
        assert!(commands.try_recv().is_err());
        Ok(())
    })
}

#[test]
fn rune_shortcut_shows_cooldown_and_multiaction_previews_fallback()
-> Result<(), Box<dyn std::error::Error>> {
    on_rune_scenario_stack(|| {
        let (link, _, outbox, _) = rune_fixture(false)?;
        #[cfg(bevy_shell)]
        let pictured = || {
            let items = link.slot_items();
            items.into_iter().map(|(slot, _)| slot).collect::<Vec<_>>()
        };
        // The button of several actions shows the one that a press would do.
        #[cfg(bevy_shell)]
        assert_eq!(pictured(), [0, 1]);
        let now = rune_cooldown(&outbox, true);
        #[cfg(bevy_shell)]
        {
            assert_eq!(pictured(), [1], "the spell is next, not the rune");
            assert_eq!(link.slot_cooldown_fills()[0], 0, "the spell is ready");
        }
        let labels = link.spell_slot_labels_at(now);
        assert_eq!(labels[1].lines().last(), Some("60000 ms"));
        assert_eq!(labels[0], "1: Next 2/2: Spell");
        #[cfg(bevy_shell)]
        assert!(
            link.slot_cooldown_fills()[1] > 0,
            "the rune icon must show an overlay"
        );
        Ok(())
    })
}

#[test]
fn archived_rune_slot_counts_visible_definition() -> Result<(), Box<dyn std::error::Error>> {
    on_rune_scenario_stack(|| {
        let (link, _, _, _) = rune_fixture(false)?;
        let labels = link.spell_slot_labels();
        assert_eq!(labels[2].lines().last(), Some("Visible: 1"));
        Ok(())
    })
}

#[test]
fn multiaction_uses_restored_mana_with_the_shortened_gift_cooldown()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{BarAction, SpellAim};
    use oteryn_session::{
        ActorCooldown, ActorCooldownKind, ActorCooldownUpdate, ActorCooldowns, ActorVitals,
        spell_catalog::{SpellCatalogEntry, encode_catalog},
    };
    use std::num::NonZeroU32;

    let (link, mut commands, outbox) = play_channel();
    let mut view = view()?;
    let spell = SpellCatalogEntry {
        cast_index: 71,
        name: "Spell".into(),
        words: "spell".into(),
        level: 1,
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
    outbox.spell_catalog_initialize(
        true,
        Some(encode_catalog(&[spell]).map_err(|e| format!("{e:?}"))?),
    )?;
    assert!(link.assign_bar_action(
        0,
        BarAction::Multi {
            actions: vec![BarAction::Spell {
                name: "Spell".into(),
                words: "spell".into(),
                aim: SpellAim::Target,
            }],
        }
    ));

    let cooldown = |expires_at_ms| ActorCooldownUpdate {
        value: ActorCooldowns {
            server_now_ms: 0,
            rtt_ms: None,
            entries: vec![ActorCooldown {
                kind: ActorCooldownKind::Spell,
                id: 71,
                expires_at_ms,
            }],
        },
        received_at: std::time::Instant::now(),
        snapshot: false,
    };
    let initial = ActorVitals {
        health: 1,
        max_health: 100,
        mana: 5,
        max_mana: 100,
        ..Default::default()
    };
    outbox.vitals(Some(initial));
    outbox.push(vec![SessionEvent::ActorCooldowns(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: cooldown(60_000),
    })]);
    view.cast(NonZeroU32::MIN);
    view.tick(&link).map_err(|_| "tick")?;
    assert!(commands.try_recv().is_err());

    outbox.push(vec![SessionEvent::GiftOfLife {
        cooldowns: AppliedDelta {
            server_sequence: 2,
            base_revision: 1,
            new_revision: 2,
            value: cooldown(0),
        },
        vitals: AppliedDelta {
            server_sequence: 3,
            base_revision: 1,
            new_revision: 2,
            value: ActorVitals {
                health: 30,
                mana: 25,
                ..initial
            },
        },
    }]);
    view.cast(NonZeroU32::MIN);
    view.tick(&link).map_err(|_| "tick")?;
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::Combat(crate::combat_input::CombatCommand::Cast(index))
        if index.get() == 71
    ));
    Ok(())
}

#[test]
fn multiaction_respects_local_cooldowns_and_handles_server_races()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::{
        ActorCooldown, ActorCooldownKind, ActorCooldownUpdate, ActorCooldowns,
        spell_catalog::{SpellCatalogEntry, encode_catalog},
    };
    use std::{
        num::NonZeroU32,
        time::{Duration, Instant},
    };

    let (link, mut commands, outbox) = play_channel();
    let mut view = view()?;
    let entries = [1, 2].map(|id| SpellCatalogEntry {
        cast_index: id,
        name: format!("Spell{id}"),
        words: format!("words{id}"),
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
    });
    outbox.spell_catalog_initialize(
        true,
        Some(encode_catalog(&entries).map_err(|e| format!("{e:?}"))?),
    )?;
    assert!(link.assign_bar_action(
        0,
        serde_json::from_str(
            r#"{"kind":"Multi","actions":[{"kind":"Spell","name":"Spell1","words":"words1"},{"kind":"Spell","name":"Spell2","words":"words2"}]}"#,
        )?,
    ));

    for replies in [
        &[(1, SpellCastDisposition::Cast)][..],
        &[(1, SpellCastDisposition::Rejected)],
        &[
            (1, SpellCastDisposition::CoolingDown),
            (2, SpellCastDisposition::Cast),
        ],
    ] {
        view.cast(NonZeroU32::MIN);
        view.tick(&link).map_err(|_| "tick")?;
        run_spell_multiaction(&outbox, commands.try_recv()?, replies)?;
        assert!(commands.try_recv().is_err());
    }
    let pressed_at = Instant::now();
    let encoded_at = pressed_at - Duration::from_millis(1100);
    outbox.push(vec![SessionEvent::ActorCooldowns(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: ActorCooldownUpdate {
            value: ActorCooldowns {
                server_now_ms: 0,
                rtt_ms: None,
                entries: vec![ActorCooldown {
                    kind: ActorCooldownKind::Spell,
                    id: 1,
                    expires_at_ms: 60000,
                }],
            },
            received_at: encoded_at + Duration::from_millis(200),
            snapshot: false,
        },
    })]);
    assert!(link.spell_slot_labels()[0].contains("Next 2/2: Spell2"));
    view.cast(NonZeroU32::MIN);
    view.tick(&link).map_err(|_| "tick")?;
    run_spell_multiaction(
        &outbox,
        commands.try_recv()?,
        &[(2, SpellCastDisposition::Cast)],
    )?;
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn multiaction_without_a_cursor_falls_through_to_the_next_action()
-> Result<(), Box<dyn std::error::Error>> {
    on_rune_scenario_stack(|| {
        let (link, mut commands, _, _) = rune_fixture(false)?;
        crate::play::mailbox::lock(&link.mailbox).bar_actions.cursor = None;
        link.cast_spell_slot(std::num::NonZeroU32::MIN);
        let queued = commands.try_recv()?;
        let index = match queued {
            PlayCommand::Combat(CombatCommand::Cast(index)) => index.get(),
            PlayCommand::BarCast(CombatCommand::Cast(index), _) => index.get(),
            other => return Err(format!("unexpected command {other:?}").into()),
        };
        assert_eq!(index, 72);
        Ok(())
    })
}

#[cfg(bevy_shell)]
#[test]
fn a_slot_press_without_a_place_under_the_pointer_shows_the_crosshair()
-> Result<(), Box<dyn std::error::Error>> {
    on_rune_scenario_stack(|| {
        let (link, mut commands, _, _) = rune_fixture(false)?;
        crate::play::mailbox::lock(&link.mailbox).bar_actions.cursor = None;
        link.cast_spell_slot(std::num::NonZeroU32::new(2).ok_or("slot")?);
        assert!(commands.try_recv().is_err());
        let mailbox = crate::play::mailbox::lock(&link.mailbox);
        assert!(mailbox.world_context.armed(), "no crosshair");
        assert!(
            mailbox
                .window_notices
                .iter()
                .all(|notice| !notice.text.contains("Cursor is outside"))
        );
        Ok(())
    })
}

#[cfg(bevy_shell)]
#[test]
fn a_refused_cast_tells_the_player_why() -> Result<(), Box<dyn std::error::Error>> {
    for (disposition, expected) in [
        (SpellCastDisposition::Cast, None),
        (
            SpellCastDisposition::CoolingDown,
            Some("Spell is cooling down"),
        ),
        (SpellCastDisposition::NotEnoughMana, Some("Not enough mana")),
    ] {
        let (link, _commands, outbox) = play_channel();
        let spell = std::num::NonZeroU32::new(71).ok_or("spell")?;
        run_spell_multiaction(
            &outbox,
            PlayCommand::Combat(CombatCommand::Cast(spell)),
            &[(71, disposition)],
        )?;
        let shown = link.take_window_notices().pop_back();
        assert_eq!(shown.as_ref().map(|notice| notice.text.as_str()), expected);
    }
    Ok(())
}

fn group_cooldowns(outbox: &Outbox, groups: &[(u32, u64)]) {
    use oteryn_session::{ActorCooldown, ActorCooldownKind, ActorCooldowns};
    outbox.push(vec![SessionEvent::ActorCooldowns(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: oteryn_session::ActorCooldownUpdate {
            value: ActorCooldowns {
                server_now_ms: 100,
                rtt_ms: None,
                entries: groups
                    .iter()
                    .map(|&(id, expires_at_ms)| ActorCooldown {
                        kind: ActorCooldownKind::Group,
                        id,
                        expires_at_ms,
                    })
                    .collect(),
            },
            received_at: std::time::Instant::now(),
            snapshot: true,
        },
    })]);
}

#[test]
fn a_multiaction_says_its_text_while_its_spell_cools_down() -> Result<(), Box<dyn std::error::Error>>
{
    on_rune_scenario_stack(|| {
        use crate::play::{BarAction, SpellAim};
        let (link, mut commands, outbox, _) = rune_fixture(false)?;
        outbox.chat_initialize(true);
        while commands.try_recv().is_ok() {}
        assert!(link.assign_bar_action(
            0,
            BarAction::Multi {
                actions: vec![
                    BarAction::Spell {
                        name: "Spell".into(),
                        words: "spell".into(),
                        aim: SpellAim::Target,
                    },
                    BarAction::Text {
                        text: "Hello travellers".into(),
                        send_automatically: true,
                    },
                ],
            },
        ));
        group_cooldowns(&outbox, &[(1, 60_100)]);
        link.cast_spell_slot(std::num::NonZeroU32::MIN);
        assert!(matches!(
            commands.try_recv()?,
            PlayCommand::ChatPublic(oteryn_client_runtime::chat::ChatIntent::Say { text, .. })
                if text == "Hello travellers"
        ));
        assert!(commands.try_recv().is_err());
        Ok(())
    })
}

/// Words written to a player cast nothing, so the cooldown of their spell holds nothing back; a
/// text that must wait for the last chat line leaves the press to the next action.
#[test]
fn a_multiaction_says_its_text_only_when_the_open_chat_can_take_it()
-> Result<(), Box<dyn std::error::Error>> {
    on_rune_scenario_stack(|| {
        use crate::play::BarAction;
        let (link, mut commands, outbox, _) = rune_fixture(false)?;
        outbox.chat_initialize(true);
        while commands.try_recv().is_ok() {}
        let say = |text: &str| BarAction::Text {
            text: text.into(),
            send_automatically: true,
        };
        let actions = vec![say("spell"), say("Hello travellers")];
        assert!(link.assign_bar_action(0, BarAction::Multi { actions }));
        group_cooldowns(&outbox, &[(1, 60_100)]);
        let pending = |pending| crate::play::mailbox::lock(&link.mailbox).chat.pending = pending;
        for (conversation, said) in [(false, "Hello travellers"), (true, "spell")] {
            if conversation {
                assert!(link.chat_open_conversation("Alice"));
            }
            pending(false);
            link.cast_spell_slot(std::num::NonZeroU32::MIN);
            let sent = format!("{:?}", commands.try_recv()?);
            assert!(sent.contains(&format!("{said:?}")), "{sent}");
            assert!(commands.try_recv().is_err());
        }

        let actions = vec![
            say("Hello travellers"),
            BarAction::Spell {
                name: "Spell".into(),
                words: "spell".into(),
                aim: crate::play::SpellAim::Target,
            },
        ];
        assert!(link.assign_bar_action(0, BarAction::Multi { actions }));
        group_cooldowns(&outbox, &[]);
        pending(true);
        link.cast_spell_slot(std::num::NonZeroU32::MIN);
        assert!(matches!(
            commands.try_recv()?,
            PlayCommand::Combat(CombatCommand::Cast(index)) if index.get() == 72
        ));
        Ok(())
    })
}

#[test]
fn a_fully_cooling_multiaction_tries_the_action_that_is_ready_first()
-> Result<(), Box<dyn std::error::Error>> {
    on_rune_scenario_stack(|| {
        let (link, mut commands, outbox, _) = rune_fixture(false)?;
        // Spell 72 is ready 30 seconds before the rune.
        group_cooldowns(&outbox, &[(1, 60_100), (2, 90_100)]);
        link.cast_spell_slot(std::num::NonZeroU32::MIN);
        assert!(matches!(
            commands.try_recv()?,
            PlayCommand::Combat(CombatCommand::Cast(index)) if index.get() == 72
        ));
        assert!(commands.try_recv().is_err());
        Ok(())
    })
}

#[cfg(bevy_shell)]
#[test]
fn the_slot_hint_tells_the_cooldown_of_a_spell_and_a_rune() -> Result<(), Box<dyn std::error::Error>>
{
    on_rune_scenario_stack(|| {
        use crate::play::{BarAction, SpellAim};
        let (link, _commands, _, _) = rune_fixture(false)?;
        assert!(link.assign_bar_action(
            3,
            BarAction::Spell {
                name: "Spell".into(),
                words: "spell".into(),
                aim: SpellAim::Target,
            }
        ));
        for (cast_index, cooldown_ms) in [(71, 2000), (72, 1500)] {
            crate::play::mailbox::lock(&link.mailbox)
                .spell_catalog
                .info
                .insert(
                    cast_index,
                    oteryn_client_ui::server_info::SpellInfo {
                        cast_index,
                        description: None,
                        cooldown_ms,
                        group_cooldowns_ms: Vec::new(),
                    },
                );
        }
        let rune = link.slot_hint(1, 50, "", false);
        assert!(rune.starts_with("Action Button 1.02\n"), "{rune}");
        assert!(rune.contains("\n Cooldown:  2s\n"), "{rune}");
        assert!(rune.contains("Use item"), "{rune}");
        let item = {
            let mailbox = crate::play::mailbox::lock(&link.mailbox);
            let Some(BarAction::Use { definition, .. }) = mailbox.bar_actions.saved.0.get(&1)
            else {
                return Err("the rune's action".into());
            };
            definition.get()
        };
        let name = Some("sudden death rune".to_owned());
        crate::play::mailbox::lock(&link.mailbox)
            .item_names
            .known
            .insert(item, name);
        let rune = link.slot_hint(1, 50, "", false);
        assert!(rune.contains("Use sudden death rune"), "{rune}");
        let spell = link.slot_hint(3, 50, "", false);
        assert!(spell.contains("\n Cooldown:  1.5s\n"), "{spell}");
        let polish = link.slot_hint(3, 50, "", true);
        assert!(polish.contains("\n Odnowienie:  1,5s\n"), "{polish}");
        Ok(())
    })
}

#[cfg(bevy_shell)]
#[test]
fn a_carried_rune_is_grey_for_a_character_that_cannot_use_it()
-> Result<(), Box<dyn std::error::Error>> {
    on_rune_scenario_stack(|| {
        let (link, _commands, outbox, _) = rune_fixture(false)?;
        assert!(!link.slot_uses()[1].grey);
        let mut entries = crate::play::mailbox::lock(&link.mailbox)
            .spell_catalog
            .catalog
            .entries()
            .to_vec();
        for entry in &mut entries {
            entry.available = false;
        }
        let catalog = oteryn_session::spell_catalog::encode_catalog(&entries);
        outbox.spell_catalog_initialize(true, Some(catalog.map_err(|e| format!("{e:?}"))?))?;
        assert!(link.slot_uses()[1].grey);
        Ok(())
    })
}
