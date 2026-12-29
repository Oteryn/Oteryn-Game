//! Exports take their measurements from the activated analyser window.
use super::*;
use oteryn_client_ui::analyser::Panel;
use std::{
    io::{self, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Event)]
pub(super) struct CopyReport(pub(super) String);

#[derive(Resource, Default)]
pub(super) struct CopyTask {
    // Keep the clipboard owner alive on X11 after publishing its selection.
    clipboard: std::sync::Arc<std::sync::Mutex<Option<bevy::clipboard::Clipboard>>>,
    pending: Option<(u64, bevy_tasks::Task<bool>)>,
}

pub(super) fn copy(event: On<CopyReport>, mut copy: ResMut<CopyTask>, owner: NonSend<HostOwner>) {
    if owner.play.is_none() || copy.pending.is_some() {
        return;
    }
    let clipboard = copy.clipboard.clone();
    let text = event.0.clone();
    copy.pending = Some((
        owner.generation(),
        bevy_tasks::IoTaskPool::get().spawn(async move {
            clipboard
                .lock()
                .unwrap_or_else(|err| err.into_inner())
                .get_or_insert_with(Default::default)
                .set_text(text)
                .is_ok()
        }),
    ));
}

pub(super) fn finish_copy(mut copy: ResMut<CopyTask>, owner: NonSend<HostOwner>) {
    let Some((generation, task)) = &mut copy.pending else {
        return;
    };
    let Some(saved) = bevy_tasks::futures::check_ready(task) else {
        return;
    };
    if *generation == owner.generation()
        && let Some(play) = &owner.play
    {
        play.link.analyser_feedback(if saved {
            labels::translate("Report copied")
        } else {
            labels::translate("Clipboard unavailable")
        });
    }
    copy.pending = None;
}

#[derive(Resource, Default)]
pub(super) struct ExportTask(Option<(u64, bevy_tasks::Task<io::Result<std::path::PathBuf>>)>);

/// A new file in the hunt report folder beside the player's settings; without such a folder
/// the player has to name the file.
pub(super) fn default_path(owner: &HostOwner, json: bool) -> std::path::PathBuf {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    let extension = if json { "json" } else { "txt" };
    owner
        .dock_layout_path()
        .and_then(|path| Some(path.parent()?.join("hunt-reports")))
        .map_or_else(Default::default, |folder| {
            folder.join(format!("hunt-{seconds}.{extension}"))
        })
}
impl ExportTask {
    pub(super) fn submit(
        &mut self,
        generation: u64,
        panel: Panel,
        path: std::path::PathBuf,
        json: bool,
    ) -> bool {
        if self.0.is_some() {
            return false;
        }
        let seconds = panel.clock.seconds();
        let end = SystemTime::now();
        let language = oteryn_client_ui::localization::current();
        self.0 = Some((
            generation,
            bevy_tasks::IoTaskPool::get().spawn(async move {
                oteryn_client_ui::localization::with_language(language, || {
                    save(&panel, &path, json, seconds, end).map(|()| path)
                })
            }),
        ));
        true
    }
}
pub(super) fn finish(mut job: ResMut<ExportTask>, owner: NonSend<HostOwner>) {
    let Some((generation, task)) = &mut job.0 else {
        return;
    };
    let Some(result) = bevy_tasks::futures::check_ready(task) else {
        return;
    };
    if *generation == owner.generation()
        && let Some(play) = &owner.play
    {
        play.link.analyser_feedback(match result {
            Ok(path) => {
                let saved = labels::translate("Hunt report saved");
                play.link
                    .analyser_notice(format!("{saved}: {}", path.display()));
                saved
            }
            Err(_) => labels::translate("Choose a new writable file path"),
        });
    }
    job.0 = None;
}
fn save(panel: &Panel, path: &Path, json: bool, seconds: u64, end: SystemTime) -> io::Result<()> {
    let content = if json {
        let elapsed = seconds.saturating_sub(
            panel.reset_at[Tool::ALL
                .iter()
                .position(|tool| *tool == Tool::Hunting)
                .ok_or_else(|| io::Error::other("Hunting interval unavailable"))?],
        );
        let hourly = |value: u64| {
            (u128::from(value) * 3600)
                .checked_div(elapsed.into())
                .unwrap_or(0)
                .min(u128::from(u64::MAX)) as u64
        };
        let end = end
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_secs();
        let loot = panel.loot_value();
        let supplies = panel.supply_cost();
        let items: Vec<_> = panel.loot.iter().map(|(item, row)| serde_json::json!({"Item":item,"Name":panel.item_info.get(item).map(|info| &info.name),"Count":row.count})).collect();
        let kills: Vec<_> = panel
            .kills_by_race
            .iter()
            .map(|(race, count)| serde_json::json!({"Race":race,"Count":count}))
            .collect();
        serde_json::to_string_pretty(&serde_json::json!({
            "SessionStart":end.saturating_sub(elapsed),"SessionEnd":end,"SessionLength":elapsed,
            "Balance":(i128::from(loot) - i128::from(supplies)).to_string(),
            "Loot":loot,"Supplies":supplies,"KilledMonsters":kills,"LootedItems":items,
            "Damage":panel.damage,"DamageHour":hourly(panel.damage),
            "Healing":panel.healing,"HealingHour":hourly(panel.healing),
            "RawXPGain":panel.raw_xp,"RawXPGainHour":hourly(panel.raw_xp),
            "XPGain":panel.gained_xp,"XPGainHour":hourly(panel.gained_xp)
        }))?
    } else {
        oteryn_client_ui::analyser::session_text_at(panel, seconds)
    };
    let directory = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if directory.ends_with("hunt-reports") {
        std::fs::create_dir_all(directory)?;
    }
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(content.as_bytes())?;
    file.persist_noclobber(path)?;
    Ok(())
}
