// One node-boot job cannot run every row journey inside its timeout (each row
// needs about 80 s), so CI runs one batch per head. `OTERYN_E2E_ROW_BATCH` is
// `start:len` over the row indices passed to `e2e_row_selected` in `journeys`;
// `all` runs every row.
const E2E_ROW_BATCH_DEFAULT: (usize, usize) = (0, 15);

fn e2e_row_batch(value: Option<&str>) -> Option<(usize, usize)> {
    match value {
        None => Some(E2E_ROW_BATCH_DEFAULT),
        Some("all") => Some((0, usize::MAX)),
        Some(text) => {
            let (start, len) = text.split_once(':')?;
            Some((start.parse().ok()?, len.parse().ok()?))
        }
    }
}

fn e2e_row_selected(index: usize) -> bool {
    let value = std::env::var("OTERYN_E2E_ROW_BATCH").ok();
    let Some((start, len)) = e2e_row_batch(value.as_deref()) else {
        evidence("e2e_row_batch invalid OTERYN_E2E_ROW_BATCH; running no rows");
        return false;
    };
    index >= start && index - start < len
}

// The packet pair every row shares, by identity: rows also release dedicated,
// core and PvP characters, whose positions are their own.
static SHARED_ROW_CHARACTERS: std::sync::OnceLock<Vec<[u8; 16]>> = std::sync::OnceLock::new();

fn share_row_characters(clients: &SeamClients<'_>) {
    let _ = SHARED_ROW_CHARACTERS.set(clients.characters.to_vec());
}

fn shared_row_character(clients: &SeamClients<'_>, index: usize) -> bool {
    SHARED_ROW_CHARACTERS
        .get()
        .is_some_and(|shared| shared.contains(&clients.characters[index]))
}

fn town_start() -> ActorPosition {
    ActorPosition {
        x: i32::from(TOWN.x),
        y: i32::from(TOWN.y),
        floor: -i16::from(TOWN.floor),
    }
}

/// Put a released shared character back at the town start. A row that needs
/// another start stages it itself. A failure is evidence only: the next
/// admission reports what it finds.
async fn reset_shared_row_character(clients: &SeamClients<'_>, index: usize) {
    if !shared_row_character(clients, index) {
        return;
    }
    if let Err(error) = Box::pin(reset_fixture_position(clients, index, town_start())).await {
        evidence(&format!(
            "e2e_row_start account={index} reset=failed error={error}"
        ));
    }
}

async fn reset_shared_row_characters(clients: &SeamClients<'_>) {
    for index in 0..clients.accounts.len() {
        reset_shared_row_character(clients, index).await;
    }
}

// A failed row can leave its socket open or its session in loss/grace; the
// next row must not inherit that state, nor the tile the row ended on.
async fn release_row_characters(clients: &SeamClients<'_>) -> TestResult {
    let mut failure = None;
    for index in 0..clients.accounts.len() {
        let released = release_unless_blocked(clients, index).await;
        if matches!(released, Ok(true)) {
            reset_shared_row_character(clients, index).await;
        } else if shared_row_character(clients, index) {
            // Still held: the next observed release puts it in town.
            character_prep::owe_town_start(clients, index);
        }
        if let Err(error) = released {
            failure.get_or_insert(error);
        }
    }
    match failure {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

#[cfg(test)]
mod e2e_row_batch_tests {
    use super::*;

    #[test]
    fn e2e_row_batch_parses_default_all_and_ranges() {
        assert_eq!(e2e_row_batch(None), Some(E2E_ROW_BATCH_DEFAULT));
        assert_eq!(e2e_row_batch(Some("all")), Some((0, usize::MAX)));
        assert_eq!(e2e_row_batch(Some("20:20")), Some((20, 20)));
        assert_eq!(e2e_row_batch(Some("20")), None);
        assert_eq!(e2e_row_batch(Some("x:1")), None);
    }
}
