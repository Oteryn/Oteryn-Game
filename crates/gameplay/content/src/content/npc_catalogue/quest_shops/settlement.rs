//! A settlement can open services at different points on the same quest.
//! These lower bounds apply in addition to individual offer predicates.
use serde::Deserialize;
use std::sync::LazyLock;

pub(super) const SOURCE: &str =
    include_str!("../../../../../../../content/quests/settlement-services.json");
#[derive(Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum Service {
    Bank,
    Trade,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    npc: String,
    minimum: i64,
    service: Service,
    source: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue {
    quest: String,
    track: String,
    services: Vec<Entry>,
}

pub struct Gate {
    pub quest: &'static str,
    pub track: &'static str,
    pub minimum: i64,
    pub service: Service,
}
pub fn gate(npc: &str) -> Result<Option<Gate>, &'static str> {
    static DATA: LazyLock<Result<Catalogue, &str>> = LazyLock::new(|| {
        let data: Catalogue =
            serde_json::from_str(SOURCE).map_err(|_| "settlement service catalogue")?;
        if !data.quest.starts_with("oteryn:quest.")
            || !data.track.starts_with("oteryn:quest-progress/")
            || data
                .services
                .iter()
                .any(|e| e.minimum <= 0 || !e.npc.starts_with("oteryn:npc.") || e.source.is_empty())
            || data.services.windows(2).any(|p| p[0].npc >= p[1].npc)
        {
            return Err("invalid settlement services");
        }
        Ok(data)
    });
    let data = DATA.as_ref().map_err(|e| *e)?;
    Ok(data.services.iter().find(|e| e.npc == npc).map(|e| Gate {
        quest: &data.quest,
        track: &data.track,
        minimum: e.minimum,
        service: e.service,
    }))
}
