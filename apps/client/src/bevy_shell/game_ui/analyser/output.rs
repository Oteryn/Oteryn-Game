//! Exports take their measurements from the activated analyser window.
use super::*;
use crate::bevy_shell::gameplay_dialogs::popup;
use oteryn_client_ui::analyser::Panel;
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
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
pub(super) struct ExportTask(Option<Export>);
struct Export {
    generation: u64,
    /// The file that the client named itself, to tell the player.
    named: Option<PathBuf>,
    task: bevy_tasks::Task<io::Result<()>>,
}

/// `Hunting_Session_<date>_<start>.txt`, as OTClient names the file.
pub(super) fn session_name(panel: &Panel, json: bool) -> String {
    let start = SystemTime::now()
        .checked_sub(std::time::Duration::from_secs(elapsed(panel)))
        .unwrap_or(UNIX_EPOCH);
    let seconds = start.duration_since(UNIX_EPOCH).unwrap_or_default();
    format!(
        "Hunting_Session_{}_{}.{}",
        crate::crash_report::Utc::at(start).date(),
        seconds.as_secs(),
        if json { "json" } else { "txt" }
    )
}

fn elapsed(panel: &Panel) -> u64 {
    let hunting = Tool::ALL.iter().position(|tool| *tool == Tool::Hunting);
    let reset = hunting.and_then(|index| panel.reset_at.get(index));
    panel
        .clock
        .seconds()
        .saturating_sub(reset.copied().unwrap_or_default())
}
impl ExportTask {
    pub(super) fn submit(
        &mut self,
        generation: u64,
        panel: Panel,
        path: PathBuf,
        json: bool,
        own_name: bool,
    ) -> &'static str {
        if self.0.is_some() {
            return labels::translate("A hunt report is being saved");
        }
        let seconds = panel.clock.seconds();
        let end = SystemTime::now();
        let language = oteryn_client_ui::localization::current();
        self.0 = Some(Export {
            generation,
            named: own_name.then(|| path.clone()),
            task: bevy_tasks::IoTaskPool::get().spawn(async move {
                oteryn_client_ui::localization::with_language(language, || {
                    let content = content(&panel, json, seconds, end)?;
                    write(&content, &path, own_name)
                })
            }),
        });
        labels::translate("Saving hunt report")
    }
}
pub(super) fn finish(mut job: ResMut<ExportTask>, owner: NonSend<HostOwner>) {
    let Some(export) = &mut job.0 else {
        return;
    };
    let Some(result) = bevy_tasks::futures::check_ready(&mut export.task) else {
        return;
    };
    if export.generation == owner.generation()
        && let Some(play) = &owner.play
    {
        if result.is_ok()
            && let Some(path) = &export.named
        {
            let saved = popup::context_caption(
                "Hunting Session data has been saved to location",
                "Dane sesji polowania zapisano w",
            );
            play.link
                .local_persistence_notice(format!("{saved} '{}'", path.display()));
        }
        play.link.analyser_feedback(if result.is_ok() {
            labels::translate("Hunt report saved")
        } else {
            labels::translate("Choose a new writable file path")
        });
    }
    job.0 = None;
}
fn content(panel: &Panel, json: bool, seconds: u64, end: SystemTime) -> io::Result<String> {
    Ok(if json {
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
    })
}
fn write(content: &str, path: &Path, replace: bool) -> io::Result<()> {
    let directory = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if replace {
        std::fs::create_dir_all(directory)?;
    }
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(content.as_bytes())?;
    if replace {
        file.persist(path)?;
    } else {
        file.persist_noclobber(path)?;
    }
    Ok(())
}
