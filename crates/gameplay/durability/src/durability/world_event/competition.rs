//! World-owned standings. A fenced native transition credits its tally inside
//! the transaction that consumes the input and advances the participant.
use super::*;
pub(crate) use oteryn_gameplay_quests::quest::reward_callbacks::ColoursFaction;

const COLOURS: &str = "colours_of_magic";

#[derive(Clone, Copy)]
struct Window {
    opens: i64,
    closes: i64,
    expires: i64,
}

impl Window {
    fn voting(self, now: i64) -> bool {
        (self.opens..self.closes).contains(&now)
    }

    fn rewarding(self, now: i64) -> bool {
        (self.closes..self.expires).contains(&now)
    }
}

fn winner(standings: &[(i16, i64)]) -> Option<i16> {
    let mut leaders = standings.iter();
    let &(entrant, votes) = leaders.next()?;
    leaders.all(|&(_, other)| other < votes).then_some(entrant)
}

async fn current_time(tx: &mut Transaction<'_, Postgres>) -> Result<i64, DurabilityError> {
    Ok(sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint")
        .fetch_one(&mut **tx)
        .await?)
}

async fn colours_window(
    tx: &mut Transaction<'_, Postgres>,
    now: i64,
) -> Result<Window, DurabilityError> {
    // March and September rounds open at the local server save on the 15th.
    // Resolve each boundary in Berlin so a DST change does not move server save.
    let (opens, closes, expires) = sqlx::query_as(
        "WITH local_day AS (
           SELECT (to_timestamp($1::bigint::double precision / 1000) AT TIME ZONE 'Europe/Berlin') AS instant
         ), season AS (
           SELECT extract(year FROM instant)::integer AS y,
                  CASE WHEN extract(month FROM instant) < 7 THEN 3 ELSE 9 END AS m
           FROM local_day
         )
         SELECT (extract(epoch FROM (make_timestamp(y,m,15,10,0,0) AT TIME ZONE 'Europe/Berlin')) * 1000)::bigint,
                (extract(epoch FROM (make_timestamp(y,m,23,10,0,0) AT TIME ZONE 'Europe/Berlin')) * 1000)::bigint,
                (extract(epoch FROM ((make_timestamp(y,m,23,10,0,0) + interval '7 days') AT TIME ZONE 'Europe/Berlin')) * 1000)::bigint
         FROM season",
    )
    .bind(now)
    .fetch_one(&mut **tx)
    .await?;
    Ok(Window { opens, closes, expires })
}

async fn round_lock(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    key: &str,
    opens: i64,
    for_vote: bool,
) -> Result<(), DurabilityError> {
    // Serialize the last vote with settlement, including a round's first row.
    let statement = if for_vote {
        "SELECT pg_advisory_xact_lock(hashtextextended('world-competition/' || encode($1,'hex') || '/' || $2 || '/' || $3::bigint::text, 0))"
    } else {
        "SELECT pg_advisory_xact_lock_shared(hashtextextended('world-competition/' || encode($1,'hex') || '/' || $2 || '/' || $3::bigint::text, 0))"
    };
    sqlx::query(statement)
        .bind(world.as_bytes().as_slice())
        .bind(key)
        .bind(opens)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn credit(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    key: &str,
    window: Window,
    entrant: i16,
) -> Result<(), DurabilityError> {
    round_lock(tx, world, key, window.opens, true).await?;
    if window.voting(current_time(tx).await?) {
        sqlx::query(
            "INSERT INTO game_world_competition_tallies(world_id,competition_key,opens_at_ms,entrant,votes)
             VALUES (encode($1,'hex')::uuid,$2,$3,$4,1)
             ON CONFLICT (world_id,competition_key,opens_at_ms,entrant)
             DO UPDATE SET votes=game_world_competition_tallies.votes+1",
        )
        .bind(world.as_bytes().as_slice())
        .bind(key)
        .bind(window.opens)
        .bind(entrant)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

async fn settled(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    key: &str,
    window: Window,
    now: i64,
) -> Result<Option<i16>, DurabilityError> {
    if !window.rewarding(now) {
        return Ok(None);
    }
    round_lock(tx, world, key, window.opens, false).await?;
    let leaders = sqlx::query_as(
        "SELECT entrant,votes FROM game_world_competition_tallies
         WHERE world_id=encode($1,'hex')::uuid AND competition_key=$2 AND opens_at_ms=$3
         ORDER BY votes DESC, entrant LIMIT 2",
    )
    .bind(world.as_bytes().as_slice())
    .bind(key)
    .bind(window.opens)
    .fetch_all(&mut **tx)
    .await?;
    Ok(winner(&leaders))
}

pub(crate) async fn credit_colours(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    entrant: ColoursFaction,
) -> Result<(), DurabilityError> {
    let now = current_time(tx).await?;
    let window = colours_window(tx, now).await?;
    if window.voting(now) {
        credit(tx, world, COLOURS, window, entrant as i16).await?;
    }
    Ok(())
}

pub(crate) async fn colours_winner(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    at_ms: i64,
) -> Result<Option<i16>, DurabilityError> {
    let window = colours_window(tx, at_ms).await?;
    settled(tx, world, COLOURS, window, at_ms).await
}

// Creature roster from TibiaWiki BR Colours of Magic revision 428851.
const FEIZ_CREATURES: &[&str] = &[
    "oteryn:creature.barbarian_brutetamer",
    "oteryn:creature.blue_djinn",
    "oteryn:creature.braindeath",
    "oteryn:creature.chakoya_windcaller",
    "oteryn:creature.dark_apprentice",
    "oteryn:creature.dark_magician",
    "oteryn:creature.deepling_spellsinger",
    "oteryn:creature.diabolic_imp",
    "oteryn:creature.draken_spellweaver",
    "oteryn:creature.dwarf_geomancer",
    "oteryn:creature.dworc_voodoomaster",
    "oteryn:creature.efreet",
    "oteryn:creature.elder_bonelord",
    "oteryn:creature.elf_arcanist",
    "oteryn:creature.green_djinn",
    "oteryn:creature.ice_witch",
    "oteryn:creature.infernalist",
    "oteryn:creature.lizard_dragon_priest",
    "oteryn:creature.lizard_magistratus",
    "oteryn:creature.lizard_snakecharmer",
    "oteryn:creature.mad_mage",
    "oteryn:creature.marid",
    "oteryn:creature.merlkin",
    "oteryn:creature.minotaur_mage",
    "oteryn:creature.necromancer",
    "oteryn:creature.orc_shaman",
    "oteryn:creature.priestess",
    "oteryn:creature.quara_hydromancer",
    "oteryn:creature.quara_hydromancer_scout",
    "oteryn:creature.raging_mage",
    "oteryn:creature.warlock",
    "oteryn:creature.witch",
];

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ColoursBonuses {
    furb_percent: i64,
    feiz_percent: i64,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static COLOURS_BONUSES: std::sync::LazyLock<ColoursBonuses> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/encounters/world-changes/colours-bonuses.json"
    ))
    .expect("invalid encounters/world-changes/colours-bonuses.json")
});

#[test]
fn loads_colours_bonuses() {
    assert!(COLOURS_BONUSES.furb_percent > 0 && COLOURS_BONUSES.feiz_percent > 0);
}

pub(crate) fn colours_xp_percent(winner: Option<i16>, shared: bool, creature: &str) -> i64 {
    match winner {
        Some(entrant) if entrant == ColoursFaction::Furb as i16 && shared => COLOURS_BONUSES.furb_percent,
        Some(entrant) if entrant == ColoursFaction::Feiz as i16
            && FEIZ_CREATURES.binary_search(&creature).is_ok() => COLOURS_BONUSES.feiz_percent,
        _ => 0,
    }
}

impl DurabilityRoot {
    pub async fn colours_potion_bonus(&self, world: WorldId, at_ms: i64) -> Result<bool, DurabilityError> {
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let green = colours_winner(&mut tx, world, at_ms).await? == Some(ColoursFaction::Fern as i16);
                    commit_semantic_read(tx, deadline).await?;
                    Ok(green)
                })
            })
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_competition_requires_a_unique_leader_and_expires_at_server_save() {
        let window = Window { opens: 10, closes: 20, expires: 30 };
        assert!(!window.voting(9));
        assert!(window.voting(10));
        assert!(window.voting(19));
        assert!(!window.voting(20));
        assert!(!window.rewarding(19));
        assert!(window.rewarding(20));
        assert!(window.rewarding(29));
        assert!(!window.rewarding(30));
        assert_eq!(winner(&[]), None);
        assert_eq!(winner(&[(1, 5), (2, 5)]), None);
        assert_eq!(winner(&[(3, 5), (2, 4)]), Some(3));
        assert_eq!(colours_xp_percent(Some(2), true, "oteryn:creature.rat"), 30);
        assert_eq!(colours_xp_percent(Some(2), false, "oteryn:creature.rat"), 0);
        assert_eq!(colours_xp_percent(Some(3), false, "oteryn:creature.ice_witch"), 25);
        assert_eq!(colours_xp_percent(Some(3), true, "oteryn:creature.rat"), 0);
    }
}
