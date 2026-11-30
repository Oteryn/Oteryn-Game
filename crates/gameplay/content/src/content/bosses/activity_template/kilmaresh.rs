//! Donor-backed form sequence on the existing Urmahlullu lever candidate.
use super::{ActivityTemplateRefusal, BossFormSequence, BossLeverCandidate};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::OnceLock};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Document {
    pub candidate: BossLeverCandidate,
    pub sequence: BossFormSequence,
    source_revision: String,
    sources: BTreeMap<String, String>,
}

impl Document {
    pub(super) fn sources_lever_digest(&self) -> Option<&str> {
        self.sources.get(&self.candidate.path).map(String::as_str)
    }
}

pub(super) fn source() -> Result<&'static Document, ActivityTemplateRefusal> {
    static DOCUMENT: OnceLock<Option<Document>> = OnceLock::new();
    DOCUMENT
        .get_or_init(|| {
            let bytes = include_bytes!(
                "../../../../../../../content/encounters/bosses/kilmaresh-urmahlullu.json"
            );
            let document: Document = serde_json::from_slice(bytes).ok()?;
            let mut raw: serde_json::Value = serde_json::from_slice(bytes).ok()?;
            raw["candidate"].as_object_mut()?.remove("sha256")?;
            raw.sort_all_objects();
            let digest = Sha256::digest(serde_json::to_vec(&raw).ok()?);
            let digest: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
            let sequence = &document.sequence;
            (document.source_revision == super::CRYSTAL_REVISION
                && document.sources.len() == 7
                && document.sources.contains_key(&document.candidate.path)
                && document
                    .sources
                    .values()
                    .all(|digest| super::hex_digest(digest))
                && document.candidate.sha256 == digest
                && sequence.is_valid(document.candidate.creature_key.as_deref()?))
            .then_some(document)
        })
        .as_ref()
        .ok_or(ActivityTemplateRefusal::InvalidSourceCapture)
}
