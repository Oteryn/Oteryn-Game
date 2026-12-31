//! Evaluate cargo restrictions inside the caller's fenced custody transaction.
use sqlx::PgConnection;
use std::sync::LazyLock;

#[derive(serde::Deserialize)]
struct Guard {
    item: String,
    services: Vec<String>,
    portals: Vec<String>,
    temple_scroll: bool,
    parcel: bool,
}

#[allow(
    clippy::expect_used,
    reason = "malformed embedded content is a build defect"
)]
static GUARDS: LazyLock<Vec<Guard>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/carried-transport-guards.json"
    ))
    .expect("carried transport guards")
});

pub(crate) enum Route<'a> {
    Service(&'a str),
    Portal(&'a str),
    TempleScroll,
}

pub(crate) async fn blocked(
    conn: &mut PgConnection,
    character: &[u8; 16],
    world: &[u8; 16],
    via: Route<'_>,
) -> Result<bool, sqlx::Error> {
    for rule in GUARDS.iter() {
        let applies = match via {
            Route::Service(key) => rule.services.iter().any(|s| s == key),
            Route::Portal(key) => rule.portals.iter().any(|s| s == key),
            Route::TempleScroll => rule.temple_scroll,
        };
        if applies && sqlx::query_scalar::<_,bool>(
            "SELECT EXISTS(SELECT 1 FROM game_quest_callback_carried(
                encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
             JOIN game_item_instances i ON i.item_instance_id=c.item
             WHERE i.lifecycle=1 AND i.definition_family='Item' AND i.definition_production_key=$3)"
        ).bind(character.as_slice()).bind(world.as_slice()).bind(&rule.item)
         .fetch_one(&mut *conn).await? { return Ok(true); }
    }
    Ok(false)
}

pub(crate) async fn parcel_blocked(
    conn: &mut PgConnection,
    parcel: &[u8; 16],
) -> Result<bool, sqlx::Error> {
    for rule in GUARDS.iter().filter(|r| r.parcel) {
        if sqlx::query_scalar::<_,bool>(
            "WITH RECURSIVE tree(item) AS (
                SELECT encode($1,'hex')::uuid UNION
                SELECT e.item_instance_id FROM tree t JOIN game_item_nested_entries e
                  ON e.parent_item_instance_id=t.item)
             SELECT EXISTS(SELECT 1 FROM tree JOIN game_item_instances i ON i.item_instance_id=tree.item
               WHERE i.lifecycle=1 AND i.definition_family='Item' AND i.definition_production_key=$2)"
        ).bind(parcel.as_slice()).bind(&rule.item).fetch_one(&mut *conn).await? {return Ok(true);}
    }
    Ok(false)
}
