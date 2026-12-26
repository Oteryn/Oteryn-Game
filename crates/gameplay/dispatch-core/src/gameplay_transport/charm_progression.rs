//! Core part of `gameplay_transport::charm_progression`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::content::ProjectEvidenceLimits;
use crate::domain::bestiary::BestiaryRace;
use crate::durability::charm_state::BestiaryCharmEntry;
use crate::durability::charm_state::BestiaryCharmFacts;
use std::sync::LazyLock;

tokio::task_local! {
    pub static GUARD_STAGE: &'static str;
}

pub(super) fn guard_recovered(error: &crate::durability::DurabilityError, attempts: u32) {
    let (Ok(stage), Some(trace)) = (
        GUARD_STAGE.try_with(|stage| *stage),
        super::connection::diagnostic_connection_trace(),
    ) else {
        return;
    };
    let session = super::format_connection_trace(trace);
    oteryn_error_codes::emit(
        "oteryn-game-server",
        &oteryn_error_codes::Line::new(
            oteryn_error_codes::Level::Warn,
            "gameplay_transport",
            "charm_guard_recovered",
        )
        .trace(&session)
        .field("session", oteryn_error_codes::FieldValue::Token(&session))
        .field("stage", oteryn_error_codes::FieldValue::Token(stage))
        .field(
            "error",
            oteryn_error_codes::FieldValue::Token(&format!("{error:?}")),
        )
        .field(
            "attempts",
            oteryn_error_codes::FieldValue::U64(u64::from(attempts)),
        ),
    );
}

/// The canonical Bestiary races and the charm facts over them; `None` when the source does not
/// decode, and the capability is then not offered.
pub struct Bestiary {
    pub races: Vec<BestiaryRace>,
    pub facts: BestiaryCharmFacts,
    pub bosses: Vec<crate::domain::bosstiary::BosstiaryBoss>,
}

pub fn bestiary() -> Option<&'static Bestiary> {
    static BESTIARY: LazyLock<Option<Bestiary>> = LazyLock::new(|| {
        // The creature reward table's evidence limits for the same source.
        let rows = crate::content::canonical_bestiary_rows(ProjectEvidenceLimits {
            max_documents: 6,
            max_document_bytes: 2_500_000,
            max_total_bytes: 8_000_000,
            max_json_depth: 10,
            max_decoded_fields: 65_000,
            max_string_bytes: 1_000_000,
            max_locator_bytes: 128,
            max_locator_segments: 5,
            max_reference_records: 4096,
            max_import_records: 1,
            max_reimport_states: 1,
        })
        .ok()?;
        let facts =
            BestiaryCharmFacts::new(rows.iter().map(|(race, charm_points)| BestiaryCharmEntry {
                race: race.clone(),
                charm_points: *charm_points,
            }))
            .ok()?;
        let bosses = crate::content::canonical_title_catalogue(ProjectEvidenceLimits {
            max_documents: 6,
            max_document_bytes: 2_500_000,
            max_total_bytes: 8_000_000,
            max_json_depth: 10,
            max_decoded_fields: 65_000,
            max_string_bytes: 1_000_000,
            max_locator_bytes: 128,
            max_locator_segments: 5,
            max_reference_records: 4096,
            max_import_records: 1,
            max_reimport_states: 1,
        })
        .ok()?
        .bosstiary;
        Some(Bestiary {
            bosses,
            races: rows.into_iter().map(|(race, _)| race).collect(),
            facts,
        })
    });
    BESTIARY.as_ref()
}

/// The canonical Bestiary races in wire index order (index = position + 1).
pub fn canonical_races() -> Option<&'static [BestiaryRace]> {
    bestiary().map(|b| b.races.as_slice())
}
