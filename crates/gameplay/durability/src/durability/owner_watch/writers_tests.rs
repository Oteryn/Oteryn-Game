//! Every durability statement that writes a row a Channel keeps in memory is on a reviewed list.
//!
//! A new writer must drop the copy that holds its row: `owner_copy` in the dispatch crate. Add
//! its line here together with that drop. Two limits: a statement inside a PostgreSQL function
//! is not seen, and neither is a table name that is put together at run time.
use std::collections::BTreeMap;
use std::path::Path;

const EQUIPMENT: &str = "game_character_equipment_state";
const SLOTS: &str = "game_character_equipment_slots";
const TIERS: &str = "game_item_tiers";
const TIMED: &str = "game_item_timed_states";
/// Their triggers write `game_item_imbuements`.
const IMBUEMENT_CHECKPOINTS: &str = "game_item_imbuement_checkpoints";
const IMBUEMENT_RECORDS: &str = "game_item_imbuement_records";
const IMBUEMENT_ITEM_RECORDS: &str = "game_item_imbuement_item_records";
const DISCOVERY: &str = "game_character_cyclopedia";
const PVP: &str = "game_character_pvp_state";
/// The entries of a quiver. A count that changes without its entry has only the proof read.
const NESTED: &str = "game_item_nested_entries";
const PROFICIENCY: &str = "game_character_proficiency";
/// The talisman levels have no other writer than the board's.
const BOARDS: &str = "game_character_task_boards";

const COPIED: [&str; 13] = [
    EQUIPMENT,
    SLOTS,
    TIERS,
    TIMED,
    "game_item_imbuements",
    IMBUEMENT_CHECKPOINTS,
    IMBUEMENT_RECORDS,
    IMBUEMENT_ITEM_RECORDS,
    DISCOVERY,
    PVP,
    NESTED,
    PROFICIENCY,
    BOARDS,
];

/// Source file, table and number of writing statements.
const REVIEWED: &[(&str, &str, usize)] = &[
    // The Character's own command: the connection drops its copies after every such command.
    ("character_atelier/custody.rs", EQUIPMENT, 1),
    ("character_atelier/custody.rs", SLOTS, 1),
    ("character_atelier/custody.rs", NESTED, 2),
    ("character_equipment.rs", EQUIPMENT, 3),
    ("character_equipment.rs", SLOTS, 5),
    ("character_equipment.rs", NESTED, 2),
    ("character_stash.rs", NESTED, 1),
    ("coin_exchange.rs", TIMED, 2),
    ("coin_exchange.rs", NESTED, 2),
    ("consume_transform.rs", SLOTS, 1),
    ("consume_transform.rs", NESTED, 2),
    ("item_craft.rs", NESTED, 3),
    ("item_craft/carried_debit.rs", NESTED, 1),
    ("item_craft/enchanting.rs", TIMED, 1),
    ("item_craft/soulpit.rs", NESTED, 2),
    ("item_craft/soulpit/entry.rs", NESTED, 1),
    ("item_fee_burn/atelier.rs", EQUIPMENT, 1),
    ("item_fee_burn/atelier.rs", SLOTS, 1),
    ("item_fee_burn/atelier.rs", NESTED, 1),
    ("item_forge_live/actions.rs", TIERS, 3),
    ("item_forge_live/actions.rs", NESTED, 3),
    ("item_imbuement.rs", IMBUEMENT_ITEM_RECORDS, 1),
    ("item_imbuement.rs", IMBUEMENT_RECORDS, 1),
    ("item_loop_move.rs", NESTED, 4),
    ("item_timed_runtime/repair.rs", TIMED, 2),
    ("item_use.rs", EQUIPMENT, 1),
    ("item_use.rs", SLOTS, 1),
    ("item_use.rs", NESTED, 1),
    ("npc_trade/hireling.rs", NESTED, 1),
    ("npc_trade/shop_options.rs", EQUIPMENT, 1),
    ("npc_trade/shop_options.rs", SLOTS, 1),
    ("npc_trade/shop_options.rs", NESTED, 1),
    ("quest_world_callback.rs", SLOTS, 1),
    ("quest_world_callback.rs", NESTED, 1),
    ("reward_claim_mint/boss_reward/delivery.rs", NESTED, 1),
    ("reward_claim_mint/charges.rs", TIMED, 1),
    ("reward_claim_mint/contents.rs", NESTED, 1),
    ("starter_grant.rs", EQUIPMENT, 1),
    ("starter_grant.rs", SLOTS, 1),
    ("starter_grant/newhaven.rs", EQUIPMENT, 1),
    ("starter_grant/newhaven.rs", SLOTS, 1),
    ("starter_grant/newhaven.rs", NESTED, 1),
    ("tutorial_viola.rs", NESTED, 1),
    // An explicit drop at the caller that arms or follows the write.
    ("character_cyclopedia/storage.rs", DISCOVERY, 1),
    ("character_proficiency.rs", PROFICIENCY, 1),
    ("character_proficiency_modification.rs", PROFICIENCY, 1),
    ("consume_transform/cake.rs", EQUIPMENT, 1),
    ("consume_transform/cake.rs", SLOTS, 1),
    ("consume_transform/cake.rs", NESTED, 1),
    ("dawnport_departure.rs", EQUIPMENT, 1),
    ("dawnport_departure.rs", SLOTS, 1),
    ("dawnport_departure.rs", NESTED, 1),
    ("imbuement.rs", IMBUEMENT_CHECKPOINTS, 1),
    ("item_loop_move/floor_transform/expiry.rs", EQUIPMENT, 1),
    ("item_timed_state.rs", EQUIPMENT, 1),
    ("item_timed_state.rs", SLOTS, 1),
    ("item_timed_state.rs", TIMED, 4),
    ("item_timed_state.rs", NESTED, 1),
    ("player_death_items.rs", EQUIPMENT, 1),
    ("player_death_items.rs", SLOTS, 1),
    ("player_death_items.rs", NESTED, 1),
    ("pvp_death_consequences.rs", PVP, 2),
    ("pvp_expiry.rs", PVP, 1),
    ("pvp_live.rs", PVP, 2),
    ("pvp_state.rs", PVP, 1),
    ("spell_item_temporal.rs", EQUIPMENT, 2),
    ("spell_item_temporal.rs", SLOTS, 2),
    ("spell_item_temporal.rs", NESTED, 2),
    ("spell_item_transaction.rs", EQUIPMENT, 1),
    ("spell_item_transaction.rs", SLOTS, 1),
    ("spell_item_transaction.rs", NESTED, 1),
    ("task_board/state.rs", BOARDS, 1),
    // Only the once-per-second proof read finds these.
    ("bazaar/items.rs", TIERS, 1),
    ("quest_state/native_kills/outfit.rs", EQUIPMENT, 1),
    ("quest_state/native_kills/outfit.rs", SLOTS, 1),
    // The entries of a corpse or of a new container. In a worn quiver only the proof read
    // would find them.
    ("item_decay_retire.rs", NESTED, 1),
    ("item_mint.rs", NESTED, 1),
    // The module's own tests.
    ("character_proficiency/read.rs", PROFICIENCY, 4),
    ("character_title.rs", NESTED, 1),
    ("character_title.rs", SLOTS, 1),
];

/// The tables of [`COPIED`] that the SQL text in `source` writes, one entry per statement.
fn written(source: &str) -> impl Iterator<Item = &'static str> {
    let words: Vec<&str> = source
        .split(|c: char| c.is_whitespace() || matches!(c, '\\' | '"' | '(' | ')' | ',' | ';'))
        .filter(|word| !word.is_empty())
        .collect();
    let target = |at: usize| {
        let word = words.get(at)?;
        let word = if word.eq_ignore_ascii_case("ONLY") {
            words.get(at + 1)?
        } else {
            word
        };
        COPIED.into_iter().find(|table| table == word)
    };
    let found: Vec<_> = words
        .iter()
        .enumerate()
        .filter_map(|(at, word)| {
            let next = |expected: &str| {
                words
                    .get(at + 1)
                    .is_some_and(|word| word.eq_ignore_ascii_case(expected))
            };
            if word.eq_ignore_ascii_case("UPDATE") {
                target(at + 1)
            } else if (word.eq_ignore_ascii_case("INSERT") && next("INTO"))
                || (word.eq_ignore_ascii_case("DELETE") && next("FROM"))
            {
                target(at + 2)
            } else {
                None
            }
        })
        .collect();
    found.into_iter()
}

/// Adds every writing statement of the production sources below `directory`.
fn scan(
    root: &Path,
    directory: &Path,
    found: &mut BTreeMap<(String, &'static str), usize>,
) -> std::io::Result<()> {
    for entry in std::fs::read_dir(directory)? {
        let path = entry?.path();
        // Test sources write their own fixtures.
        if path.file_stem().is_none_or(|name| {
            let name = name.to_string_lossy();
            name.ends_with("tests") || name.ends_with("_test") || name.starts_with("test_")
        }) {
            continue;
        }
        if path.is_dir() {
            scan(root, &path, found)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            let name = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            for table in written(&std::fs::read_to_string(&path)?) {
                *found.entry((name.clone(), table)).or_default() += 1;
            }
        }
    }
    Ok(())
}

#[test]
fn every_writer_of_a_copied_row_is_reviewed() -> std::io::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/durability");
    let mut found = BTreeMap::new();
    scan(&root, &root, &mut found)?;
    let reviewed: BTreeMap<_, _> = REVIEWED
        .iter()
        .map(|(file, table, count)| (((*file).to_owned(), *table), *count))
        .collect();
    assert_eq!(
        reviewed.len(),
        REVIEWED.len(),
        "one line per file and table"
    );
    let unreviewed: Vec<_> = found
        .iter()
        .filter(|(key, count)| reviewed.get(*key) != Some(*count))
        .collect();
    let gone: Vec<_> = reviewed
        .keys()
        .filter(|key| !found.contains_key(*key))
        .collect();
    assert!(
        unreviewed.is_empty() && gone.is_empty(),
        "a writer of a row that Channels keep in memory changed. Make it drop the copy \
         (dispatch `owner_copy`), then list it here. New or changed: {unreviewed:?}; gone: {gone:?}"
    );
    Ok(())
}

#[test]
fn the_scan_reads_every_form_of_a_writing_statement() {
    let tables: Vec<_> = written(
        r#"query("UPDATE game_item_tiers t SET tier=1"); query("INSERT \
           INTO game_character_pvp_state(character_id) SELECT 1 ON CONFLICT DO UPDATE SET revision=2");
           query("DELETE FROM ONLY game_item_timed_states"); query("SELECT * FROM game_item_tiers FOR UPDATE");"#,
    )
    .collect();
    assert_eq!(tables, [TIERS, PVP, TIMED]);
}
