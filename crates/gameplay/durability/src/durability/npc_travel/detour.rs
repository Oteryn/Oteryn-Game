//! Receipt-backed detours. Preview before checking the landing tile, then
//! repeat the decision under the same character lock as the fare burn.
use super::*;
use crate::durability::receipt_random::draw;
use oteryn_gameplay_content::content::npc_catalogue::travel::TravelRoute;
use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Deserialize)]
pub struct Passage {
    pub npc: &'static str,
    pub service: &'static str,
    pub keyword: &'static str,
    pub quest_gate: &'static str,
    pub warning: Vec<String>,
    pub question: &'static str,
    pub departure: &'static str,
    pub destinations: Vec<Destination>,
    wreck_route: &'static str,
    daily_seconds: i32,
    repeat_shipwreck_percent: u8,
    islands: Vec<Cell>,
}
#[derive(Deserialize)]
pub struct Destination {
    pub name: &'static str,
    pub gold: u64,
    #[serde(flatten)]
    cell: Cell,
}
#[derive(Deserialize, Clone, Copy)]
struct Cell {
    x: i32,
    y: i32,
    z: i16,
}

pub static PASSAGE: LazyLock<Result<Passage, serde_json::Error>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/services/travel/r4_secret_library.json"
    ))
});

impl Passage {
    pub fn applies(&self, route: &TravelRoute) -> bool {
        route.service == self.service
            && (route.route.key == self.keyword || route.route.key == self.wreck_route)
    }

    async fn select(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        character: CharacterId,
        occurrence: [u8; 16],
        route: &mut TravelRoute,
    ) -> Result<(), DurabilityError> {
        let port = self
            .destinations
            .iter()
            .find(|p| p.name == route.keyword && p.gold == route.route.price)
            .ok_or(DurabilityError::InvalidStoredState)?;
        let last: Option<bool> = sqlx::query_scalar(
            "SELECT arrived_at > clock_timestamp() - make_interval(secs => $3::int)
             FROM game_newhaven_travel_receipts
             WHERE character_id=encode($1,'hex')::uuid AND route=$2 AND arrived_at IS NOT NULL
             ORDER BY created_xact_id DESC LIMIT 1",
        )
        .bind(character.as_bytes().as_slice())
        .bind(format!("{}/{}", self.service, self.wreck_route))
        .bind(self.daily_seconds)
        .fetch_optional(&mut **tx)
        .await?;
        let island = match last {
            None => Some(0),
            Some(true) => None,
            Some(false)
                if draw(tx, character, (occurrence, 0), self.wreck_route, 100).await?
                    <= self.repeat_shipwreck_percent =>
            {
                let count = u8::try_from(self.islands.len())
                    .map_err(|_| DurabilityError::InvalidStoredState)?;
                Some(usize::from(
                    draw(tx, character, (occurrence, 1), self.wreck_route, count).await? - 1,
                ))
            }
            Some(false) => None,
        };
        let (key, cell) = if let Some(index) = island {
            (
                self.wreck_route,
                *self
                    .islands
                    .get(index)
                    .ok_or(DurabilityError::InvalidStoredState)?,
            )
        } else {
            (self.keyword, port.cell)
        };
        route.route.key = key.into();
        let target = &mut route.route.destination;
        (target.x, target.y, target.floor) = (cell.x, cell.y, cell.z);
        Ok(())
    }
}

impl DurabilityRoot {
    pub async fn preview_detour(
        &self,
        character: CharacterId,
        occurrence: [u8; 16],
        mut route: TravelRoute,
    ) -> Result<TravelRoute, DurabilityError> {
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx =
                        crate::durability::db::begin_semantic_transaction(holder, deadline).await?;
                    PASSAGE
                        .as_ref()
                        .map_err(|_| DurabilityError::InvalidStoredState)?
                        .select(&mut tx, character, occurrence, &mut route)
                        .await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(route)
                })
            })
            .await
    }
}

pub(super) async fn valid(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
    request: &PaidTravelRequest,
) -> Result<bool, DurabilityError> {
    let passage = PASSAGE
        .as_ref()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    if !passage.applies(&request.route) {
        return Ok(true);
    }
    let mut expected = request.route.clone();
    passage
        .select(
            tx,
            character,
            request.arrival.occurrence.as_bytes(),
            &mut expected,
        )
        .await?;
    Ok(expected == request.route
        && expected.quest_gate.as_deref() == Some(passage.quest_gate)
        && !expected.postman)
}

#[test]
fn detour_destinations_are_complete() -> Result<(), String> {
    let passage = PASSAGE.as_ref().map_err(ToString::to_string)?;
    assert!(!passage.islands.is_empty() && passage.repeat_shipwreck_percent <= 100);
    assert!(
        passage
            .destinations
            .iter()
            .all(|p| p.gold > 0 && passage.question.contains(&format!("{} gold", p.gold)))
    );
    Ok(())
}
