//! Boot composition of the admitted quest state and its source journal.

use super::{
    boot_report::{self, Refusal, Step},
    serve::BootError,
};

use oteryn_gameplay_dispatch::gameplay_transport::quest_log::QuestLogLines;
use oteryn_gameplay_quests::quest::{
    QuestStateCatalogue,
    loader::{LoweredQuestState, QuestLoadError},
};
use std::sync::Arc;

type Loaded = (Arc<QuestStateCatalogue>, QuestLogLines, String);

#[cfg(test)]
pub(crate) fn load_quest_catalogue(
    load: impl FnOnce(&str) -> Result<LoweredQuestState, QuestLoadError>,
    content_revision: &str,
) -> Result<Loaded, BootError> {
    let (loaded, _) = load_counted(load, content_revision)?;
    Ok(loaded)
}

pub(super) fn load_boot_quest_catalogue(
    load: impl FnOnce(&str) -> Result<LoweredQuestState, QuestLoadError>,
    content_revision: &str,
) -> Result<Loaded, BootError> {
    boot_report::start(Step::Quests);
    let (loaded, count) =
        boot_report::complete_detailed(Step::Quests, load_counted(load, content_revision))?;
    boot_report::loaded(Step::Quests, count);
    Ok(loaded)
}

fn load_counted(
    load: impl FnOnce(&str) -> Result<LoweredQuestState, QuestLoadError>,
    content_revision: &str,
) -> Result<(Loaded, usize), Refusal> {
    if !oteryn_gameplay_dispatch::gameplay_transport::validate_quest_reward_offers() {
        return Err(BootError::ContentActivation("quest NPC offer catalogue").into());
    }
    oteryn_gameplay_dispatch::gameplay_transport::load_step_content()
        .map_err(|error| Refusal::content("step content", error))?;
    let lowered = load(content_revision)
        .map_err(|error| Refusal::content("quest state catalogue", format_args!("{error:?}")))?;
    let loaded = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&lowered)
        .map_err(|error| Refusal::content("quest log catalogue", error))?;
    for excluded in &loaded.exclusions {
        super::serve::event(&format!(
            "event=quest_log_excluded quest={} mission={} reason={}",
            excluded.quest,
            excluded.mission.as_deref().unwrap_or("*"),
            excluded.reason
        ));
    }
    let content = oteryn_gameplay_dispatch::gameplay_transport::quest_log::with_shared_seasons(
        loaded.content,
    )
    .map_err(|_| BootError::ContentActivation("seasonal quest log"))?;
    let lines =
        oteryn_gameplay_dispatch::gameplay_transport::quest_log::QuestLogLines::new(content)
            .ok_or(BootError::ContentActivation("quest log line bounds"))?;
    // TASKBOARD-1: the code-built weekly Task Board quest joins the lowered quests.
    let catalogue = oteryn_gameplay_quests::quest::task_board::extend(lowered.catalogue())
        .map_err(|_| BootError::ContentActivation("task board quest"))?;
    let counts = lowered.counts();
    let line = format!(
        "event=quest_catalogue state=loaded content_revision={content_revision} quests={} transitions={} not_supported={} not_supported_explicit={} not_supported_inexact={}",
        counts.quests,
        counts.transitions,
        counts.not_supported,
        counts.explicit_computed,
        counts.inexact,
    );
    // The weekly Task Board key is appended by the extension above.
    Ok(((Arc::new(catalogue), lines, line), counts.quests + 1))
}

#[cfg(test)]
#[test]
fn boot_report_records_quest_load_error_code() -> Result<(), serde_json::Error> {
    let result = load_boot_quest_catalogue(
        |_| Err(QuestLoadError::Json("malformed fixture".to_owned())),
        "test.revision",
    );
    assert!(matches!(
        result,
        Err(BootError::ContentActivation("quest state catalogue"))
    ));
    let report = serde_json::to_value(boot_report::snapshot())?;
    assert!(report["steps"].as_array().is_some_and(|steps| {
        steps.iter().any(|step| {
            step["name"] == "quests" && step["status"] == "failed" && step["error_code"] == "E2011"
        })
    }));
    Ok(())
}

#[cfg(test)]
#[test]
fn quest_load_failure_logs_the_broken_file() -> Result<(), String> {
    let lines = oteryn_error_codes::capture(|| {
        let _ = load_boot_quest_catalogue(
            |_| {
                Err(QuestLoadError::Json(
                    "broken-quest.json: expected value at line 3 column 1".to_owned(),
                ))
            },
            "test.revision",
        );
    });
    let failed: Vec<_> = lines
        .iter()
        .filter(|line| line.contains("event=boot_step_failed"))
        .collect();
    assert_eq!(failed.len(), 1, "{lines:?}");
    let line = oteryn_error_codes::parse_line(failed[0]).map_err(|e| format!("{e:?}"))?;
    let detail = line.detail.ok_or("detail")?;
    assert!(detail.contains("quest state catalogue"), "{detail}");
    assert!(detail.contains("broken-quest.json"), "{detail}");
    Ok(())
}
