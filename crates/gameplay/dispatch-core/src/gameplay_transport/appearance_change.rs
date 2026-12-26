//! What an observer sees of the requested players.
use oteryn_protocol_oteryn::appearance as wire;

#[derive(Debug, Clone)]
pub struct Observation {
    pub catalogue: wire::Catalogue,
    pub bindings: Vec<wire::Binding>,
    /// Requested entities deliberately omitted while their appearance is unobservable.
    pub skipped: Vec<wire::EntityRef>,
}
