use super::play_channel;
use crate::combat_input::{CombatCommand, PlayCommand};
use crate::play::{BarAction, Outbox, PlayLink, SpellAim, mailbox::lock};
use oteryn_client_runtime::world_interaction::{Selection, Target};
use oteryn_session::{
    ActorPosition, AppliedDelta, EntityDetail, EntityKind, EntityRef, GatedSnapshot, SessionEvent,
    SpellTargetPosition, StepDirection, WorldSpatialEntity,
    spell_catalog::{
        STATE_DOMAIN_ACTOR_SPELL_CATALOG, SpellCatalog, SpellCatalogEntry,
        encode_catalog_for_session,
    },
};
use std::num::NonZeroU32;

type Error = Box<dyn std::error::Error>;

const CURSOR: SpellTargetPosition = SpellTargetPosition {
    x: 101,
    y: 100,
    floor: 7,
};
const CAST_CURSOR: PlayCommand = PlayCommand::Combat(CombatCommand::CastCursor {
    spell: NonZeroU32::MIN,
    position: CURSOR,
    direction: Some(StepDirection::East),
});
const CAST_AT: PlayCommand = PlayCommand::Combat(CombatCommand::CastAt {
    spell: NonZeroU32::MIN,
    position: CURSOR,
});

fn spell(name: &str, words: &str, level: u32, mana: u32, flag: Option<bool>) -> SpellCatalogEntry {
    SpellCatalogEntry {
        cast_index: NonZeroU32::MIN.get(),
        name: name.into(),
        words: words.into(),
        level,
        mana,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: vec![],
        rune_item: None,
        needs_direction: None,
        target_or_direction: flag,
    }
}

fn payload(entry: &SpellCatalogEntry, selected: bool) -> Result<Vec<u8>, Error> {
    encode_catalog_for_session(std::slice::from_ref(entry), false, selected)
        .map_err(|error| format!("{error:?}").into())
}

fn assign_cursor_spell(link: &PlayLink, outbox: &Outbox, entry: &SpellCatalogEntry) {
    outbox.hotkey_own_actor(Some(WorldSpatialEntity {
        motion: None,
        entity: EntityRef {
            identity: [1; 16],
            generation: 1,
        },
        display_name: None,
        kind: EntityKind::Player,
        position: ActorPosition {
            x: 100,
            y: 100,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    }));
    let position = ActorPosition {
        x: CURSOR.x,
        y: CURSOR.y,
        floor: CURSOR.floor,
    };
    lock(&link.mailbox).bar_actions.cursor = Some((
        Target::Position(position),
        Selection {
            position,
            binding: None,
        },
    ));
    assert!(link.assign_bar_action(
        0,
        BarAction::Spell {
            name: entry.name.clone(),
            words: entry.words.clone(),
            aim: SpellAim::Cursor,
        },
    ));
}

#[test]
fn spell_catalog_snapshot_wire_flag_wins_over_shipped_targeting() -> Result<(), Error> {
    let shipped_target_or_direction: &[&str] =
        include!(concat!(env!("OUT_DIR"), "/spell_target_or_direction.rs"));
    for entry in [
        spell("Light Healing", "exura", 8, 20, Some(true)),
        spell("Death Echo", "exevo mort ora", 120, 150, Some(true)),
    ] {
        assert!(!shipped_target_or_direction.contains(&entry.words.as_str()));
        let (link, mut commands, outbox) = play_channel();
        outbox.spell_catalog_initialize_for_session(
            true,
            false,
            true,
            Some(payload(&entry, true)?),
        )?;
        assign_cursor_spell(&link, &outbox, &entry);

        link.cast_spell_slot(NonZeroU32::MIN);
        assert_eq!(commands.try_recv()?, CAST_CURSOR, "{}", entry.name);
    }
    Ok(())
}

#[test]
fn spell_catalog_snapshot_uses_shipped_targeting_only_when_wire_flag_is_absent() -> Result<(), Error>
{
    let (link, mut commands, outbox) = play_channel();
    let mut entry = spell("Flame Strike", "exori flam", 8, 20, None);
    assign_cursor_spell(&link, &outbox, &entry);
    for selected in [false, true] {
        outbox.spell_catalog_initialize_for_session(
            true,
            false,
            selected,
            Some(payload(&entry, selected)?),
        )?;
        link.cast_spell_slot(NonZeroU32::MIN);
        assert_eq!(commands.try_recv()?, CAST_CURSOR);
    }

    entry.target_or_direction = Some(false);
    outbox.spell_catalog_initialize_for_session(true, false, true, Some(payload(&entry, true)?))?;
    link.cast_spell_slot(NonZeroU32::MIN);
    assert_eq!(
        commands.try_recv()?,
        PlayCommand::Combat(CombatCommand::CastFacing {
            spell: NonZeroU32::MIN,
            direction: Some(StepDirection::East),
        }),
    );
    Ok(())
}

#[test]
fn spell_catalog_replacement_updates_an_assigned_spells_cursor_route() -> Result<(), Error> {
    let (link, mut commands, outbox) = play_channel();
    let mut entry = spell("Death Echo", "exevo mort ora", 120, 150, Some(false));
    outbox.spell_catalog_initialize_for_session(true, false, true, Some(payload(&entry, true)?))?;
    assign_cursor_spell(&link, &outbox, &entry);
    link.cast_spell_slot(NonZeroU32::MIN);
    assert_eq!(commands.try_recv()?, CAST_AT);

    for (base_revision, flag, expected) in [(1, true, CAST_CURSOR), (2, false, CAST_AT)] {
        entry.target_or_direction = Some(flag);
        let revision = base_revision + 1;
        outbox.push(vec![SessionEvent::GatedSnapshotReplaced(AppliedDelta {
            server_sequence: revision,
            base_revision,
            new_revision: revision,
            value: GatedSnapshot {
                domain_id: STATE_DOMAIN_ACTOR_SPELL_CATALOG,
                snapshot_type: 1,
                revision,
                payload: payload(&entry, true)?,
            },
        })]);
        link.cast_spell_slot(NonZeroU32::MIN);
        assert_eq!(commands.try_recv()?, expected, "revision {revision}");
    }
    Ok(())
}

#[test]
fn position_spell_keeps_cast_at_when_field_12_is_true_and_field_13_is_not_true() -> Result<(), Error>
{
    let (link, mut commands, outbox) = play_channel();
    let mut entry = spell("Death Echo", "exevo mort ora", 120, 150, None);
    entry.needs_direction = Some(true);
    assign_cursor_spell(&link, &outbox, &entry);

    for flag in [None, Some(false)] {
        entry.target_or_direction = flag;
        let selected = flag.is_some();
        let encoded = encode_catalog_for_session(std::slice::from_ref(&entry), true, selected)
            .map_err(|error| format!("{error:?}"))?;
        outbox.spell_catalog_initialize_for_session(true, true, selected, Some(encoded))?;
        link.cast_spell_slot(NonZeroU32::MIN);
        assert_eq!(commands.try_recv()?, CAST_AT, "field 13: {flag:?}");
    }
    Ok(())
}

#[test]
fn rune_uses_the_wire_flag_and_skips_the_shipped_targeting_table() -> Result<(), Error> {
    let (link, mut commands, outbox) = play_channel();
    let mut entry = spell("Sudden Death Rune", "", 45, 0, Some(true));
    entry.rune_item = Some(3155);
    outbox.spell_catalog_initialize_for_session(true, false, true, Some(payload(&entry, true)?))?;
    assign_cursor_spell(&link, &outbox, &entry);
    link.cast_spell_slot(NonZeroU32::MIN);
    assert_eq!(commands.try_recv()?, CAST_CURSOR);

    let facing = PlayCommand::Combat(CombatCommand::CastFacing {
        spell: NonZeroU32::MIN,
        direction: Some(StepDirection::East),
    });
    entry.target_or_direction = None;
    outbox.spell_catalog_initialize_for_session(true, false, true, Some(payload(&entry, true)?))?;
    link.cast_spell_slot(NonZeroU32::MIN);
    assert_eq!(commands.try_recv()?, facing);

    // The wire requires empty rune words. A local collision isolates the fallback guard.
    entry.words = "exori flam".into();
    let shipped: &[&str] = include!(concat!(env!("OUT_DIR"), "/spell_target_or_direction.rs"));
    assert!(shipped.contains(&entry.words.as_str()));
    assign_cursor_spell(&link, &outbox, &entry);
    lock(&link.mailbox)
        .spell_catalog
        .catalog
        .replace(SpellCatalog {
            revision: 1,
            entries: vec![entry],
        });
    link.cast_spell_slot(NonZeroU32::MIN);
    assert_eq!(commands.try_recv()?, facing);
    Ok(())
}
