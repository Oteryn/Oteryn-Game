//! World Board text projected from the current reset and live occurrence owners.
use super::*;
use oteryn_gameplay_world_change::{daily::DailyWorldChanges, owner::is_active};
use std::borrow::Cow;

impl DurabilityRoot {
    /// Read the current World's Board lines under the live player fence.
    pub async fn world_board_announcements(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        epoch: u64,
    ) -> Result<Vec<Cow<'static, str>>, CharacterProgressionError> {
        let recovery = authority.record_for(self).map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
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
                       AND change_key='granary_watch' AND kill_goal IS NOT NULL FOR SHARE"
                ).bind(world.as_bytes().as_slice()).bind(epoch.to_string()).fetch_optional(&mut *tx).await?;
                let grimvale = change_active(&mut tx, world, "grimvale").await?;
                let lumberjack = change_active(&mut tx, world, "lumberjack").await?;
                lines.extend(daily_lines(&day, fury, grimvale, lumberjack)?.map(Cow::Borrowed));
                if let Some((count, goal, active)) = granary {
                    if count > goal || active != (count < goal) {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    lines.push(Cow::Owned(if active {
                        format!("Granary Watch: defeat rats anywhere on this world before the next save. Cleared {count}/{goal}.")
                    } else {
                        format!("Granary Watch complete: {count}/{goal} rats cleared. The granaries are secure until the next save.")
                    }));
                }
            }
            if bank_robbery::announced(&mut tx, world, epoch).await? {
                lines.push(Cow::Borrowed(bank_robbery::BOARD_LINE));
            }
            commit_semantic_transaction(tx, deadline).await?;
            Ok(Ok(lines))
        })).await?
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
        "nightmare_isle/ankrahmun-north" => "A sandstorm travels through Darama, leading to isles full of deadly creatures inside a nightmare. Avoid the Ankhramun tar pits!.",
        "nightmare_isle/darashia-north" => "A sandstorm travels through Darama, leading to isles full of deadly creatures inside a nightmare. Avoid the northernmost coast!",
        "nightmare_isle/darashia-west" => "A sandstorm travels through Darama, leading to isles full of deadly creatures inside a nightmare. Avoid the river near Drefia!",
        _ => return Err(DurabilityError::InvalidStoredState),
    };
    Ok([
        (is_active(day, "fire_from_the_earth"), "The volcano on Goroma sends its fiery message into the sky. A lot of creatures are flooding the lands together with its lava."),
        (fury, "A fiery fury gate has opened near one of the major cities somewhere in Tibia."),
        (grimvale, "The full moon has a strange impact on the island of Grimvale. The small forest there seems darker, filled with nightly howls."),
        (lumberjack, "Looks like the Queen's own royal trees are being cut down! The lumberjacks responsible shall be put to justice."),
        (true, nightmare),
        (is_active(day, "oriental_trader"), "Oriental ships sighted! A trader for exotic creature products may currently be visiting Carlin, Ankrahmun or Liberty Bay."),
        (is_active(day, "stampede"), "Stampede! The Ape God has stirred up Tiquanda's elephants again!"),
        (is_active(day, "thawing"), "Judging by the unnerved mammoths in Svargrond, enough snow has melted away to reveal some very special flora."),
    ]
    .into_iter()
    .filter_map(|(active, text)| active.then_some(text)))
}
