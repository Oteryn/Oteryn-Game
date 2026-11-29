use oteryn_session::test_support::wire::item_view::{self, STATE_DOMAIN_CHARACTER_INVENTORY};

/// Replay only the admitted server's exact domain payload and negotiated layout.
#[test]
#[ignore = "requires a fresh C20b live capture"]
fn c20b_inventory_loss_renders_in_live_panel() -> Result<(), Box<dyn std::error::Error>> {
    let directory = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .ok_or("C20b replay requires a fresh capture directory")?;
    let directory = std::path::Path::new(&directory);
    let payload = std::fs::read(directory.join("c20b-inventory.bin"))?;
    let metadata = std::fs::read_to_string(directory.join("c20b-expected.txt"))?;
    let field = |key: &str| -> Result<&str, Box<dyn std::error::Error>> {
        let mut values = metadata.lines().filter_map(|line| {
            let (name, value) = line.split_once('=')?;
            (name == key).then_some(value)
        });
        let value = values.next().ok_or_else(|| format!("C20b missing {key}"))?;
        if values.next().is_some() {
            return Err(format!("C20b duplicate {key}").into());
        }
        Ok(value)
    };
    let session = field("session")?;
    assert_eq!(session, std::env::var("OTERYN_C20B_REPLAY_SESSION")?);
    assert_eq!(
        field("domain")?.parse::<u32>()?,
        STATE_DOMAIN_CHARACTER_INVENTORY
    );
    assert_eq!(field("sequence")?.parse::<u64>()?, 0);
    assert!(field("revision")?.parse::<u64>()? > 0);
    assert!(!payload.is_empty());
    assert_eq!(payload.len(), field("bytes")?.parse::<usize>()?);
    let inventory = item_view::decode_character_inventory_with_appearances(
        &payload,
        field("equip_drop")?.parse()?,
        field("appearances")?.parse()?,
    )
    .map_err(|error| format!("C20b inventory decode: {error:?}"))?;
    let (link, _commands, outbox) = crate::play::play_channel();
    outbox.inventory_initialize(Some(inventory), false);
    let panel = link.inventory_panel();
    let inventory = panel.inventory.as_ref().ok_or("C20b inventory panel unavailable")?;
    let backpack = inventory
        .main_backpack
        .ok_or("C20b replay backpack missing")?;
    assert_eq!(
        backpack.item_definition_ref.get(),
        field("backpack")?.parse::<u32>()?
    );
    assert_eq!(backpack.appearance_id, 2853);
    assert_eq!(backpack.count.get(), 1);
    assert!(inventory.entries.is_empty());
    assert_eq!(panel.rows(), vec![backpack]);
    assert!(link.inventory_select(backpack.handle));
    assert_eq!(link.inventory_panel().selected_item(), Some(backpack));
    assert_eq!(field("entries")?.parse::<usize>()?, 0);
    assert_eq!(
        inventory.equipment.len(),
        field("equipment")?.parse::<usize>()?
    );
    Ok(())
}
