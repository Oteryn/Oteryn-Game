use super::*;

#[test]
fn gap_0609_drop_references_follow_server_row_order() -> Result<(), &'static str> {
    let detail = format!("Health: 20\r\n{LOOT_HEADER}Gold Coin: 1-2\r\n  Toad Leg: 1\r\n");
    let definition = NonZeroU32::new(42);
    let rows = drop_rows(&detail, vec![None, definition]).ok_or("valid drop rows")?;
    assert_eq!(
        rows,
        [
            DropRow {
                label: "Gold Coin: 1-2".into(),
                definition: None
            },
            DropRow {
                label: "  Toad Leg: 1".into(),
                definition
            },
        ],
    );
    assert!(drop_rows(&detail, vec![definition]).is_none());
    Ok(())
}

#[test]
fn a_loot_line_gives_its_name_counts_and_chance() {
    let detail = format!(
        "Health: 20\r\n{LOOT_HEADER}Gold coin: 1-20, 250000 ppm\r\n  \
         Book: Lore: 1-1, table selection (conditional on parent)\r\nNo loot entries\r\n"
    );
    let rows = text_rows(&detail);
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows[0].loot(),
        Some(Loot {
            depth: 0,
            name: "Gold coin",
            counts: (1, 20),
            chance: Some(250_000),
        })
    );
    assert_eq!(
        rows[1].loot(),
        Some(Loot {
            depth: 1,
            name: "Book: Lore",
            counts: (1, 1),
            chance: None,
        })
    );
    assert_eq!(rows[2].loot(), None);
    assert!(text_rows("Health: 20").is_empty());
}
