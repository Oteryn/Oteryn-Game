//! Promotion seller documented by TibiaWiki BR, `Rotem_Valos` and `Vocation_Promotion`.

use super::service::Record;
use crate::content::{
    ProjectV2Declaration, ProjectV2DefinitionRef, ProjectV2Family, ProjectV2Identity,
};

pub const NPC: &str = "oteryn:npc.rotem_valos";
pub const PROMOTION_SERVICE: &str = "oteryn:service.promotion.rotem_valos";

pub(super) fn declarations(
    records: &[Record<'_>],
) -> Vec<(ProjectV2DefinitionRef, ProjectV2Declaration)> {
    let Some(&(reference, declaration)) = records
        .iter()
        .find(|(reference, _)| reference.family == ProjectV2Family::Npc && reference.key == NPC)
    else {
        return Vec::new();
    };
    let promotion = ProjectV2DefinitionRef {
        family: ProjectV2Family::Service,
        key: PROMOTION_SERVICE.into(),
        revision: "definition-r1".into(),
    };
    if records
        .iter()
        .any(|(reference, _)| **reference == promotion)
    {
        return Vec::new();
    }
    let mut npc = declaration.clone();
    let ProjectV2Declaration::Npc { services, .. } = &mut npc else {
        return Vec::new();
    };
    services.push(promotion.clone());
    services.sort();
    let service = ProjectV2Declaration::Service {
        identity: ProjectV2Identity {
            key: promotion.key.clone(),
            revision: promotion.revision.clone(),
        },
        bank: false,
        offers: Vec::new(),
        recipes: Vec::new(),
        routes: Vec::new(),
        fields: Vec::new(),
    };
    vec![(reference.clone(), npc), (promotion, service)]
}
