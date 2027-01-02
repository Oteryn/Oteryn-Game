//! Use the speaker's own voice turn, or the World announcement cadence for quiet bankers.
use super::*;
use crate::content::ProjectV2SpeechMode;
use crate::durability::world_event::bank_robbery::banker_city;
use std::sync::LazyLock;

type Cries = BTreeMap<String, (String, String)>;
fn cry(key: &str) -> Option<&'static (String, String)> {
    static CRIES: LazyLock<Result<Cries, serde_json::Error>> = LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/npcs/bank-robbery-cries.json"
        ))
    });
    CRIES.as_ref().ok()?.get(key)
}

pub(super) fn profile(book: &NpcVoiceBook, key: &str) -> Option<VoiceProfile> {
    if let Some(profile) = book.profiles.get(key) {
        return Some(profile.clone());
    }
    let (name, text) = cry(key)?;
    let cadence = book.profiles.get(TOWNCRYER)?;
    Some(VoiceProfile {
        name: name.clone(),
        interval_ms: cadence.interval_ms,
        chance_ppm: cadence.chance_ppm,
        lines: vec![VoiceLine {
            text: text.clone(),
            mode: ProjectV2SpeechMode::Say,
        }],
    })
}

impl<H: crate::gameplay_transport::npc_command::host::NpcHost>
    crate::gameplay_transport::npc_command::host::NpcOwner<'_, '_, '_, '_, H>
{
    pub(super) async fn banker_voice(
        &self,
        cycle: &NpcVoiceCycle,
        key: &str,
        mut proposal: NpcVoiceProposal,
    ) {
        let Some(city) = banker_city(key) else { return };
        let actor = proposal.occurrence.actor;
        let closed = if self.host.owner_copies().robbery_in(city) == Some(false) {
            false
        } else {
            let Ok(closed) = self
                .root
                .bank_robbery_in_city(
                    self.character,
                    self.holder,
                    actor.runtime_scope(),
                    actor.scope_generation(),
                    self.reset_epoch,
                    city,
                )
                .await
            else {
                return;
            };
            closed
        };
        if closed {
            let Some((_, text)) = cry(key) else { return };
            proposal.line = VoiceLine {
                text: text.clone(),
                mode: ProjectV2SpeechMode::Say,
            };
        } else if !cycle.book.profiles.contains_key(key) {
            return;
        }
        let runtime = self.runtime.lock().await;
        if runtime.pinned_movement_context() == cycle.context && runtime.npc_key(actor) == Some(key)
        {
            self.host.chat().publish_npc_voice(&runtime, &proposal);
        }
    }
}

pub(super) fn speaker(key: &str) -> bool {
    cry(key).is_some()
}
