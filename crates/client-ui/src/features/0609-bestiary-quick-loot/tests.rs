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
