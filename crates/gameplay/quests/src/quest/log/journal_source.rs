//! Interpret admitted journal templates, preserving their source part order.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::super::loader::{LoweredQuestState, QuestTextRef};
use super::source_texts::SourceTexts;
use super::{JournalPiece, JournalText, QuestJournal};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Journal {
    None,
    Fixed {
        text_ref: QuestTextRef,
    },
    Template {
        parts: Vec<QuestTextRef>,
        reads: Vec<String>,
    },
    PerStage {
        stages: Vec<Stage>,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Stage {
    value: i64,
    text_ref: Option<QuestTextRef>,
    template: Option<Template>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Template {
    parts: Vec<QuestTextRef>,
    reads: Vec<String>,
}

pub(super) fn track(lowered: &LoweredQuestState, source: &str) -> Option<String> {
    let path = source.split_once(":quest-progress/")?.1;
    let data = super::PROJECTIONS.as_ref().ok()?;
    let prefix = if source.starts_with(&data.bloody_tusks_source) {
        &data.bloody_tusks_prefix
    } else {
        &data.progress_prefix
    };
    let key = format!("{prefix}{path}");
    (lowered.source_track(&key) == Some(source)).then_some(key)
}

impl Journal {
    // None is a fact-only exclusion: no admitted, ordered binding. Errors are broken content.
    pub(super) fn lower(
        &self,
        lowered: &LoweredQuestState,
        texts: &SourceTexts,
    ) -> Result<Option<QuestJournal>, String> {
        Ok(Some(match self {
            Self::None => QuestJournal::None,
            Self::Fixed { text_ref } => {
                QuestJournal::Fixed(JournalText::Text(texts.resolve(text_ref)?.into()))
            }
            Self::Template { parts, reads } => {
                let Some(text) = template(parts, reads, lowered, texts)? else {
                    return Ok(None);
                };
                QuestJournal::Fixed(text)
            }
            Self::PerStage { stages } => {
                let mut entries = BTreeMap::new();
                for stage in stages {
                    let text = match (&stage.text_ref, &stage.template) {
                        (Some(reference), None) => {
                            JournalText::Text(texts.resolve(reference)?.into())
                        }
                        (None, Some(value)) => {
                            let Some(text) = template(&value.parts, &value.reads, lowered, texts)?
                            else {
                                return Ok(None);
                            };
                            text
                        }
                        _ => return Err("ambiguous journal stage".into()),
                    };
                    if entries.insert(stage.value, text).is_some() {
                        return Err("duplicate journal stage".into());
                    }
                }
                QuestJournal::PerStage(entries)
            }
        }))
    }
}

fn template(
    parts: &[QuestTextRef],
    reads: &[String],
    lowered: &LoweredQuestState,
    texts: &SourceTexts,
) -> Result<Option<JournalText>, String> {
    let resolved = parts
        .iter()
        .map(|part| texts.resolve(part))
        .collect::<Result<Vec<_>, _>>()?;
    let ([reference], [text]) = (parts, resolved.as_slice()) else {
        return Ok(None);
    };
    // The merged source records the set of reads. A multi-counter entry needs
    // its exact argument order as well as an admitted track for each argument.
    let tracks = match reads {
        [read] => {
            let Some(key) = track(lowered, &format!("canary:quest-progress/{read}")) else {
                return Ok(None);
            };
            vec![key]
        }
        [enfeebled, frazzlemaws]
            if reference.sha256
                == "030435699e631a7d9fd8bd1cbbdea212192d5c4e726c39055d5e1ec83fc46965"
                && enfeebled == "quest/u11_40/threatened_dreams/mission02/enfeebled_count"
                && frazzlemaws == "quest/u11_40/threatened_dreams/mission02/frazzlemaws_count" =>
        {
            // Crystal data-global/lib/core/quests.lua:6250–6255 prints
            // frazzlemaws before silencers. Both admitted counters start at zero.
            let [enfeebled, frazzlemaws] = super::super::threatened_dreams::NIGHTMARE_KILL_COUNTS;
            if [frazzlemaws, enfeebled]
                .iter()
                .any(|key| lowered.catalogue().track(key).is_none())
            {
                return Ok(None);
            }
            vec![frazzlemaws.into(), enfeebled.into()]
        }
        _ => return Ok(None),
    };
    if text.matches('%').count() != tracks.len() || text.matches("%d").count() != tracks.len() {
        return Ok(None);
    }
    let mut pieces = Vec::with_capacity(2 * tracks.len() + 1);
    let mut tracks = tracks.into_iter();
    for part in text.split("%d") {
        pieces.push(JournalPiece::Text(part.into()));
        if let Some(key) = tracks.next() {
            pieces.push(JournalPiece::Track(key));
        }
    }
    Ok(Some(JournalText::Template(pieces)))
}
