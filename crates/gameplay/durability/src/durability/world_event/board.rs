//! World Board text projected from the current reset and live occurrence owners.
use super::*;
use oteryn_gameplay_world_change::{announcements, daily::DailyWorldChanges, owner::is_active};
use oteryn_protocol_oteryn::chat::MAX_CHAT_TEXT_BYTES;
use std::borrow::Cow;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Lines<'a> {
    granary_active: &'a str,
    granary_complete: &'a str,
    ankrahmun_north: &'a str,
    darashia_north: &'a str,
    darashia_west: &'a str,
    volcano: &'a str,
    fury_gates: &'a str,
    grimvale: &'a str,
    lumberjack: &'a str,
    oriental_trader: &'a str,
    stampede: &'a str,
    thawing: &'a str,
    /// More changes by key, announced below the lines above.
    #[serde(default)]
    changes: announcements::Texts,
}

#[allow(
    clippy::expect_used,
    reason = "invalid embedded text is a build defect"
)]
static LINES: std::sync::LazyLock<Lines<'static>> = std::sync::LazyLock::new(|| {
    parse(include_str!(
        "../../../../../../content/encounters/world-changes/world-board.json"
    ))
});

#[allow(
    clippy::expect_used,
    reason = "invalid embedded text is a build defect"
)]
fn parse(source: &str) -> Lines<'_> {
    assert!(source.trim_start().starts_with('{'));
    let lines: Lines = serde_json::from_str(source).expect("invalid world-board text");
    for line in [lines.granary_active, lines.granary_complete] {
        assert!(
            line.split_once("{count}")
                .is_some_and(|(_, tail)| tail.contains("{goal}"))
        );
    }
    // Two markers in each granary line, the object itself and the optional map of changes,
    // whose own texts hold no marker.
    let braces = 5 + usize::from(source.contains("\"changes\""));
    assert_eq!(source.matches('{').count(), braces);
    assert_eq!(source.matches('}').count(), braces);
    assert!(announcements::valid(&lines.changes, MAX_CHAT_TEXT_BYTES));
    lines
}

#[test]
fn embedded_world_board_loads() {
    std::sync::LazyLock::force(&LINES);
}

#[test]
fn a_world_board_file_may_add_changes_by_key() {
    let source =
        include_str!("../../../../../../content/encounters/world-changes/world-board.json");
    let object = source.trim_end().strip_suffix('}').unwrap_or_default();
    let object = object.split("\"changes\"").next().unwrap_or_default();
    let object = object.trim_end().trim_end_matches(',');
    let extended = format!("{object}, \"changes\": {{\"spider_nest\": \"A \\\"nest\\\"\"}}}}");
    let lines = parse(&extended);
    assert_eq!(lines.thawing, LINES.thawing);
    assert_eq!(
        lines.changes.get("spider_nest").map(String::as_str),
        Some("A \"nest\"")
    );
}

impl DurabilityRoot {
    /// Read the current World's Board lines under the live player fence.
    pub async fn world_board_announcements(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        epoch: u64,
    ) -> Result<Vec<Cow<'static, str>>, CharacterProgressionError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    let world = fence.runtime_scope.world_id();
                    let current: Option<String> = sqlx::query_scalar(
                "SELECT reset_epoch::text FROM game_world_reset_read_locked(encode($1,'hex')::uuid)"
            ).bind(world.as_bytes().as_slice()).fetch_optional(&mut *tx).await?;
                    if current.as_deref().unwrap_or("0") != epoch.to_string()
                        || !bank_robbery::player_fenced(&mut tx, &node, &fence).await?
                    {
                        return Ok(Err(CharacterProgressionError::AuthorityRejected));
                    }
                    let mut lines = Vec::new();
                    if epoch != 0 {
                        let Some(day) = changes::load(&mut tx, world, epoch).await? else {
                            return Ok(Err(CharacterProgressionError::AuthorityRejected));
                        };
                        // Use the same occurrence gates as Channel boot for mutable world changes.
                        // Read them in key order, as the occurrence writers do.
                        let fury = change_active(&mut tx, world, "fury_gates").await?;
                        let granary: Option<(i64, i64, bool)> = sqlx::query_as(
                            "SELECT counter,kill_goal,active FROM game_world_change_states
                     WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2::text::numeric
                       AND change_key='granary_watch' AND kill_goal IS NOT NULL FOR SHARE",
                        )
                        .bind(world.as_bytes().as_slice())
                        .bind(epoch.to_string())
                        .fetch_optional(&mut *tx)
                        .await?;
                        let grimvale = change_active(&mut tx, world, "grimvale").await?;
                        let lumberjack = change_active(&mut tx, world, "lumberjack").await?;
                        lines.extend(
                            daily_lines(&day, fury, grimvale, lumberjack)?.map(Cow::Borrowed),
                        );
                        let more = super::announcements::active_lines(
                            &mut tx,
                            world,
                            &day,
                            &LINES.changes,
                        )
                        .await?;
                        lines.extend(more.into_iter().map(Cow::Borrowed));
                        if let Some((count, goal, active)) = granary {
                            if count > goal || active != (count < goal) {
                                return Err(DurabilityError::InvalidStoredState);
                            }
                            lines.push(Cow::Owned(if active {
                                granary_line(LINES.granary_active, count, goal)
                            } else {
                                granary_line(LINES.granary_complete, count, goal)
                            }));
                        }
                    }
                    if bank_robbery::announced(&mut tx, world, epoch).await? {
                        lines.push(Cow::Borrowed(bank_robbery::BOARD_LINE));
                    }
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(lines))
                })
            })
            .await?
    }
}

// Global's world_board.lua supplies Fury Gates, Yasir and the Nightmare Isles variants.
// The World Board article in the Tibia Fandom archive records the other live messages.
fn daily_lines(
    day: &DailyWorldChanges,
    fury: bool,
    grimvale: bool,
    lumberjack: bool,
) -> Result<impl Iterator<Item = &'static str>, DurabilityError> {
    let nightmare = match day.nightmare_isles {
        "nightmare_isle/ankrahmun-north" => LINES.ankrahmun_north,
        "nightmare_isle/darashia-north" => LINES.darashia_north,
        "nightmare_isle/darashia-west" => LINES.darashia_west,
        _ => return Err(DurabilityError::InvalidStoredState),
    };
    Ok([
        (is_active(day, "fire_from_the_earth"), LINES.volcano),
        (fury, LINES.fury_gates),
        (grimvale, LINES.grimvale),
        (lumberjack, LINES.lumberjack),
        (true, nightmare),
        (is_active(day, "oriental_trader"), LINES.oriental_trader),
        (is_active(day, "stampede"), LINES.stampede),
        (is_active(day, "thawing"), LINES.thawing),
    ]
    .into_iter()
    .filter_map(|(active, text)| active.then_some(text)))
}

#[allow(clippy::expect_used, reason = "granary markers checked on load")]
fn granary_line(template: &str, count: i64, goal: i64) -> String {
    let (before, tail) = template.split_once("{count}").expect("granary count");
    let (middle, after) = tail.split_once("{goal}").expect("granary goal");
    format!("{before}{count}{middle}{goal}{after}")
}
