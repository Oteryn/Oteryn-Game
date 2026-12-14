use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case, count, count_for_item, item_ref, move_for_player, runtime};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_session::world_map::MapDefinition;
use runtime::inventory::{ItemMoveDestination::Ground, WorldTilePosition};
use std::time::Duration;

pub(super) const MAILBOX: &str = "oteryn:item.tibia.i3501";
const RECIPIENT: &str = "Mail Recipient";
const TILE: WorldTilePosition = WorldTilePosition {
    x: 8,
    y: 0,
    floor: 7,
};

#[test]
fn client_e2e_e09_mailbox_drop_delivers_letter_and_refuses_unknown_recipient() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(Case::E09)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use crate::durability::guild_chat_fixture as chars;
    let recipient = chars::sid(91, 1);
    chars::historical_character(
        &h.pool,
        91,
        crate::domain::CharacterId::from_bytes(recipient).map_err(debug)?,
        chars::sid(91, 2),
        id(42),
        RECIPIENT,
    )
    .await?;
    let letter = "oteryn:item.tibia.i3505";
    super::super::item_forge_fixtures::support::seed_items(
        h,
        &[(90, letter, 1, 0), (91, letter, 1, 0)],
    )
    .await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (seed, text) in [(90, RECIPIENT), (91, "Nobody In Fixture")] {
        let item = id(seed);
        sqlx::query("INSERT INTO game_item_text_revisions VALUES(encode($1,'hex')::uuid,1)")
            .bind(item.as_slice())
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_item_texts(item_instance_id,text,written_at,text_revision) VALUES(encode($1,'hex')::uuid,$2,now(),1)")
            .bind(item.as_slice()).bind(text).execute(&mut *tx).await?;
    }
    tx.commit().await?;

    let letter = item_ref(owner, letter)?;
    let mailbox = MapDefinition::Item(item_ref(owner, MAILBOX)?);
    support::play_selected(owner, admitted, async |mut client| {
        let map = client.world_map_snapshot().ok_or("joined world map")?;
        assert!(map.tiles.iter().any(|tile| (tile.position.x, tile.position.y, tile.position.floor) == (TILE.x, TILE.y, TILE.floor)
            && tile.items.iter().any(|item| item.definition == mailbox)));
        let inventory = client.inventory().ok_or("carried letters")?.clone();
        let mut letters = inventory.entries.iter().filter(|entry| entry.item_definition_ref == letter).map(|entry| entry.handle);
        let unknown = letters.next().ok_or("newer unknown-recipient letter")?;
        let valid = letters.next().ok_or("older addressed letter")?;
        assert!(letters.next().is_none());

        assert_eq!(move_for_player(&mut client, unknown, Ground(TILE)).await?, "Item move refused");
        assert_eq!(client.inventory(), Some(&inventory));
        assert_eq!(count(h, "SELECT count(*) FROM game_mail_operations").await?, 0);
        assert_eq!(move_for_player(&mut client, valid, Ground(TILE)).await?, "Item moved");
        tokio::time::timeout(Duration::from_secs(20), async {
            while !client.inventory().is_some_and(|inventory| {
                inventory.entries.iter().all(|entry| entry.handle != valid)
            }) {
                client.wait_for_events(Duration::from_secs(20)).await?;
            }
            Ok::<_, oteryn_session::SessionError>(())
        }).await??;
        assert!(client.inventory().ok_or("remaining letter")?.entries.iter().any(|entry| entry.handle == unknown));
        let delivered: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_item_character_inbox_locations l JOIN game_item_instances i USING(item_instance_id) WHERE i.item_instance_id=encode($1,'hex')::uuid AND l.character_id=encode($2,'hex')::uuid AND i.definition_production_key='oteryn:item.tibia.i3506')")
            .bind(id(90).as_slice()).bind(recipient.as_slice()).fetch_one(&h.pool).await?;
        assert!(delivered);
        assert_eq!(count_for_item(h, "SELECT count(*) FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid", 91).await?, 1);
        assert_eq!(count(h, "SELECT count(*) FROM game_mail_operations").await?, 1);
        Ok(())
    }).await
}
