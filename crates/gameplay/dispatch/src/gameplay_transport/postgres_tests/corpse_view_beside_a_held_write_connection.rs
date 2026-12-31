//! The first look into a stored corpse keeps its copy, so the next one is answered while another
//! owner has the write connection.
use super::TestResult;
use super::fixture::{Harness, debug};
use super::two_player_world_fixtures::{lay_corpse, run_two_players};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::AdmittedSession;
use std::time::Duration;

const SWORD: &str = "oteryn:item.tibia.i3264";

#[test]
fn a_seen_corpse_opens_again_beside_a_held_writer_postgres() -> TestResult {
    run_two_players("corpse_view_beside_writes", exercise)
}

async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    players: [AdmittedSession; 2],
) -> TestResult {
    let (corpse, sword) = lay_corpse(owner, harness, players[0], SWORD).await?;
    owner
        .open_list(true)
        .await
        .ok_or("one list for one Channel")?;
    let first = owner
        .read_shown_corpse(corpse)
        .await
        .map_err(debug)?
        .ok_or("the corpse")?;
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].item.item_instance_id, sword);

    let held =
        crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready()).map_err(debug)?;
    let again = tokio::time::timeout(Duration::from_secs(1), owner.read_shown_corpse(corpse))
        .await?
        .map_err(debug)?;
    assert_eq!(again, Some(first));
    drop(held);
    Ok(())
}
