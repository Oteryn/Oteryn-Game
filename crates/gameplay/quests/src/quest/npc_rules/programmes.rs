//! The source NPC programmes by their part in the runtime, from `content/quests/npc-programmes`,
//! and the pinned source files of `content/quests/npc-source-custody`.
use super::NpcRuleDocument;
use crate::r4_entries::{R4_NPC_PROGRAMMES, R4_NPC_SOURCE_CUSTODY, parse_rows};
use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
    /// Kept in the runtime catalogue.
    Runtime,
    /// Retains the predecessor definition even without a donor track.
    AdditiveLegacy,
    /// Retains no predecessor definition.
    NoLegacyDefinition,
}

/// A row names a programme key, a quest, or both.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    kind: Kind,
    #[serde(default)]
    quest: Option<String>,
    #[serde(default)]
    program: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceFile {
    path: String,
    sha256: String,
}

/// A document with `program` is selected by that key, otherwise by `quest`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Custody {
    quest: String,
    #[serde(default)]
    program: Option<String>,
    revision: String,
    files: Vec<SourceFile>,
    pub(super) refusal: String,
}

impl Custody {
    /// Whether this row binds the document and the document departs from it.
    pub(super) fn refuses(&self, document: &NpcRuleDocument) -> bool {
        let selected = match &self.program {
            Some(program) => document.program_key.as_ref() == Some(program),
            None => document.quest == self.quest,
        };
        selected
            && (document.quest != self.quest
                || document.source_files.len() != self.files.len()
                || document
                    .source_files
                    .iter()
                    .zip(&self.files)
                    .any(|(file, pinned)| {
                        file.revision != self.revision
                            || file.path != pinned.path
                            || file.sha256 != pinned.sha256
                    }))
    }
}

fn parse(documents: &[(&str, &str)]) -> Result<Vec<Row>, String> {
    let mut rows = Vec::new();
    for (name, row) in parse_rows::<Row>(documents)? {
        if row.quest.is_none() && row.program.is_none() {
            return Err(format!("{name}: row without quest or programme"));
        }
        rows.push(row);
    }
    Ok(rows)
}

static PROGRAMMES: LazyLock<Result<Vec<Row>, String>> = LazyLock::new(|| parse(R4_NPC_PROGRAMMES));

static CUSTODY: LazyLock<Result<Vec<Custody>, String>> = LazyLock::new(|| {
    Ok(parse_rows(R4_NPC_SOURCE_CUSTODY)?
        .into_iter()
        .map(|(_, row)| row)
        .collect())
});

/// The lookups cannot report an invalid document, so the loader refuses it first.
pub(in crate::quest) fn check() -> Result<(), String> {
    PROGRAMMES.as_ref().map_err(Clone::clone)?;
    custody().map(|_| ())
}

pub(super) fn custody() -> Result<&'static [Custody], String> {
    CUSTODY.as_ref().map(Vec::as_slice).map_err(Clone::clone)
}

/// Whether a row of `kind` names exactly this quest and programme. A `runtime` row names one
/// of the two, so it matches either.
pub(super) fn listed(kind: Kind, quest: &str, program: Option<&str>) -> bool {
    PROGRAMMES.as_ref().is_ok_and(|rows| {
        rows.iter().filter(|row| row.kind == kind).any(|row| {
            if kind == Kind::Runtime {
                row.quest.as_deref() == Some(quest)
                    || row.program.is_some() && row.program.as_deref() == program
            } else {
                row.quest.as_deref() == Some(quest) && row.program.as_deref() == program
            }
        })
    })
}
