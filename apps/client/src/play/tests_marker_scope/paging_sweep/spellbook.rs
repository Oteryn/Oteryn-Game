//! The spell list and the spellbook, whose pages the Magical Archives join by themselves.
use super::*;

#[test]
fn sweep_journal_paging_preserves_newer_spellbook_filters() -> Result<(), Error> {
    use crate::play::feature_0287_actor_spell_catalog::view::SpellbookFilter;
    use oteryn_client_runtime::spell_catalog::spellbook_details::{
        DetailedSpell, PAGE_SIZE, Page, Query,
    };
    for accepted in [false, true] {
        let case = Case::new();
        case.outbox.bevy_journal_spellbook_select();
        assert!(case.link.spellbook_open());
        let _ = case.feature()?;
        let reply = |page| {
            Page {
                page,
                total: (PAGE_SIZE * 3) as u16,
                entries: (1..=PAGE_SIZE)
                    .map(|index| DetailedSpell {
                        spell: spell(index as u32),
                        vocations: 1,
                        premium: false,
                        magic_level: 0,
                    })
                    .collect(),
            }
            .encode()
            .ok_or("spellbook page")
        };
        case.outbox
            .bevy_journal_spellbook_result(&response(true, reply(0)?));
        let mut app = case.app("journal")?;
        // The window joins the pages of the book and asks for the next one by itself.
        let page = |case: &Case| -> Result<Query, Error> {
            Ok(Query::decode(&case.feature()?.payload).ok_or("page query")?)
        };
        assert_eq!(page(&case)?.page, 1);
        app.update();
        case.idle("in-flight spellbook paging");
        case.outbox
            .bevy_journal_spellbook_result(&response(accepted, reply(1)?));
        app.update();
        if accepted {
            assert_eq!(page(&case)?.page, 2);
            case.outbox
                .bevy_journal_spellbook_result(&response(true, reply(2)?));
            app.update();
        }
        case.idle("a refused or complete spellbook asked again");
        let filter = SpellbookFilter {
            search: "heal".into(),
            ..Default::default()
        };
        assert!(case.link.spellbook_request(filter.clone(), 0));
        assert_eq!(page(&case)?, filter.query(0));
        case.outbox
            .bevy_journal_spellbook_result(&response(accepted, reply(0)?));
        assert_eq!(
            case.link.spellbook_state().filter,
            filter,
            "the paging changed the newer search"
        );
        case.before_init_with(&mut app, |app| app.update())?;
    }
    Ok(())
}

fn catalogue(count: u32) -> Result<Vec<u8>, Error> {
    use oteryn_session::spell_catalog::encode_catalog;
    let entries = (1..=count).map(spell).collect::<Vec<_>>();
    encode_catalog(&entries).map_err(|error| dbg_error(error).into())
}

fn spell(cast_index: u32) -> oteryn_session::spell_catalog::SpellCatalogEntry {
    oteryn_session::spell_catalog::SpellCatalogEntry {
        cast_index,
        name: format!("Heal {cast_index}"),
        words: format!("test {cast_index}"),
        level: 1,
        mana: 0,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: Vec::new(),
        rune_item: None,
        needs_direction: None,
        target_or_direction: None,
    }
}

fn replace_catalogue(case: &Case, count: u32) -> Result<(), Error> {
    case.outbox.push(vec![SessionEvent::GatedSnapshotReplaced(
        oteryn_session::AppliedDelta {
            server_sequence: 2,
            base_revision: 1,
            new_revision: 2,
            value: oteryn_session::GatedSnapshot {
                domain_id: 100,
                snapshot_type: 1,
                revision: 2,
                payload: catalogue(count)?,
            },
        },
    )]);
    assert_eq!(
        case.link.spell_catalog_panel().catalog.entries().len(),
        count as usize
    );
    Ok(())
}

#[test]
fn sweep_fallback_spell_catalogue_replacement_waits_for_projection() -> Result<(), Error> {
    let case = Case::new();
    case.outbox
        .spell_catalog_initialize(true, Some(catalogue(1)?))?;
    case.link.spell_catalog_open();
    let mut app = case.app("journal")?;
    replace_catalogue(&case, 33)?;
    choose(&mut app, "archive.spells", 32)?;
    assert_eq!(
        case.link.spell_catalog_panel().selection,
        0,
        "a click on the old list chose from the unseen catalogue"
    );
    app.update();
    // By name "Heal 9" is the last of the 33.
    choose(&mut app, "archive.spells", 32)?;
    assert_eq!(case.link.spell_catalog_panel().selection, 8);
    app.update();
    let words = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .any(|text| text.0 == "'test 9'");
    assert!(words, "the replacement did not reach the details");
    case.before_init_with(&mut app, |app| app.update())?;
    Ok(())
}
