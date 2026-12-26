//! Server-selected promotion and blessing services require the NPC's own admitted Service reference.
use crate::content::ProjectV2DefinitionRef;
use crate::content::{ProjectV2Declaration, ProjectV2Draft, ProjectV2Family, ProjectV2Identity};

pub const PHOENIX_PREPARATION: &str = "oteryn:service.blessing.phoenix_prerequisite";
pub const PHOENIX_SERVICE: &str = "oteryn:service.blessing.the_spark_of_the_phoenix";
pub const PHOENIX_STORAGE: &str = "oteryn:blessing.the_spark_of_the_phoenix";

pub fn nonpremium_binding(service: &str, npc: &str) -> bool {
    super::s10_nonquest::nonpremium_binding(service, npc)
}

/// Materialize original Oteryn Service declarations on the existing source-bound NPCs.
pub fn install(draft: &mut ProjectV2Draft) -> Result<(), &'static str> {
    let catalogue = BlessingCatalogue::load()?;
    let source = premium_bindings()?;
    let mut bindings = source.promotions.clone();
    bindings.push(source.henricus.clone());
    for blessing in catalogue
        .blessings
        .into_iter()
        .filter(|blessing| blessing.premium)
    {
        for npc in blessing.npcs {
            bindings.push((npc, blessing.service.clone()));
        }
    }
    bindings.sort();
    for (npc_key, service_key) in bindings {
        if draft.state.declarations.iter().any(|record|matches!(record,ProjectV2Declaration::Service {identity,..} if identity.key==service_key)) {return Err("Premium Service already declared");}
        let Some(ProjectV2Declaration::Npc {services,..})=draft.state.declarations.iter_mut().find(|record|matches!(record,ProjectV2Declaration::Npc {identity,..} if identity.key==npc_key)) else {return Err("Premium NPC is absent");};
        services.push(ProjectV2DefinitionRef {
            family: ProjectV2Family::Service,
            key: service_key.clone(),
            revision: "definition-r1".into(),
        });
        services.sort();
        draft
            .state
            .declarations
            .push(ProjectV2Declaration::Service {
                identity: ProjectV2Identity {
                    key: service_key,
                    revision: "definition-r1".into(),
                },
                bank: false,
                offers: vec![],
                recipes: vec![],
                routes: vec![],
                fields: vec![],
            });
    }
    super::s10_nonquest::install(draft)?;
    draft.core.project_revision = "npc-premium-services-20261022-r1".into();
    Ok(())
}
use crate::content::blessing_catalogue::{Blessing, BlessingCatalogue};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PremiumNpcService {
    Promotion { service: String },
    Blessing(Blessing),
    Henricus,
    PhoenixPreparation,
}

pub fn resolve(npc: &str, services: &[ProjectV2DefinitionRef]) -> Vec<PremiumNpcService> {
    let mut offered = Vec::new();
    let Some(stem) = npc.strip_prefix("oteryn:npc.") else {
        return offered;
    };
    let promotion = format!("oteryn:service.promotion.{stem}");
    if services.iter().any(|reference| reference.key == promotion) {
        offered.push(PremiumNpcService::Promotion { service: promotion });
    }
    let Ok(source) = premium_bindings() else {
        return offered;
    };
    if npc == source.henricus.0
        && services
            .iter()
            .any(|reference| reference.key == source.henricus.1)
    {
        offered.push(PremiumNpcService::Henricus);
    }
    if npc == source.phoenix_npc
        && services
            .iter()
            .any(|reference| reference.key == PHOENIX_PREPARATION)
    {
        offered.push(PremiumNpcService::PhoenixPreparation);
    }
    if let Ok(catalogue) = BlessingCatalogue::load() {
        for blessing in catalogue.blessings {
            if ((blessing.premium && blessing.npcs.iter().any(|key| key == npc))
                || (!blessing.premium && nonpremium_binding(&blessing.service, npc)))
                && services
                    .iter()
                    .any(|reference| reference.key == blessing.service)
            {
                offered.push(PremiumNpcService::Blessing(blessing));
            }
        }
    }
    offered
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PremiumBindings {
    promotions: Vec<(String, String)>,
    henricus: (String, String),
    phoenix_npc: String,
}

static PREMIUM_BINDINGS: std::sync::LazyLock<Result<PremiumBindings, serde_json::Error>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/npcs/premium-services.json"
        ))
    });

#[test]
fn premium_bindings_loads() -> Result<(), &'static serde_json::Error> {
    let data = PREMIUM_BINDINGS.as_ref()?;
    assert!(!data.promotions.is_empty());
    assert!(
        data.promotions
            .iter()
            .all(|(npc, service)| npc.split_once('.').map(|(_, stem)| stem)
                == service.rsplit_once('.').map(|(_, stem)| stem))
    );
    Ok(())
}

fn premium_bindings() -> Result<&'static PremiumBindings, &'static str> {
    PREMIUM_BINDINGS
        .as_ref()
        .map_err(|_| "premium service bindings")
}
pub(super) fn phoenix_npc() -> Result<&'static str, &'static str> {
    Ok(&premium_bindings()?.phoenix_npc)
}
