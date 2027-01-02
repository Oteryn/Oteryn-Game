//! The shared native owner reads the source onUseExtra prefix from a fenced
//! roster and revalidates it before applying effects.

use crate::durability::activity_handoff::boss_room::{BossRoomDefinition, QualifiedBossPadPrefix};
use crate::durability::activity_handoff::{
    ActivityEnterRequest, ActivityHandoffOwner, ActivityRefusal,
};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn qualify_source_pad_prefix(
        &self,
        definition: &BossRoomDefinition,
        request: &ActivityEnterRequest,
        wire: [u8; 32],
    ) -> Result<Result<Option<QualifiedBossPadPrefix>, ActivityRefusal>, ()> {
        if !PADS.bosses.contains(&definition.boss_key.as_str()) {
            return Ok(Ok(None));
        }
        if !(definition.policy.minimum_players..=definition.policy.maximum_players)
            .contains(&request.participants.len())
        {
            return Ok(Err(ActivityRefusal::PartyCount));
        }
        let mut ordered = request.participants.clone();
        if ordered
            .iter()
            .any(|p| !definition.lever_positions.contains(&p.source_position.cell))
        {
            return Ok(Err(ActivityRefusal::Position));
        }
        ordered.sort_by_key(|p| {
            definition
                .lever_positions
                .iter()
                .position(|cell| *cell == p.source_position.cell)
        });
        let Some(principal) = ordered.iter().find(|p| {
            p.source.character_id.as_bytes() == request.initiating_character_id.as_bytes()
        }) else {
            return Ok(Err(ActivityRefusal::Position));
        };
        let command = CommandRef::new(
            principal.source.game_session_id,
            CommandId::new(request.command_id).map_err(|_| ())?,
        );
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(barrier) = crate::gameplay_transport::boss_activity::PRE_BOSS_PAD_QUALIFICATION
            .try_with(std::sync::Arc::clone)
        {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let owner = ActivityHandoffOwner::new(self.root.clone());
        let prefix =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
                self.root,
            )
            .retry_preflight("boss_pad_qualification", || {
                owner.read_source_pad_prefix(
                    self.character,
                    self.holder,
                    definition,
                    &ordered,
                    command,
                    wire,
                )
            })
            .await;
        let prefix = match prefix {
            Ok(prefix) => prefix,
            Err(error)
                if error.is_holder_unavailable()
                    || matches!(
                        error,
                        crate::durability::DurabilityError::RootPassDeadlineExceeded
                    ) =>
            {
                return Ok(Err(ActivityRefusal::Busy));
            }
            Err(_) => return Err(()),
        };
        let Some(prefix) = prefix else {
            return Ok(Err(ActivityRefusal::AuthorityRejected));
        };
        Ok(Ok(Some(prefix)))
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PadsContent {
    #[serde(borrow)]
    pub bosses: Vec<&'static str>,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static PADS: std::sync::LazyLock<PadsContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/encounters/extra-pads.json"
    ))
    .expect("invalid encounters/extra-pads content")
});

#[test]
pub fn load_pads_content() {
    assert!(!PADS.bosses.is_empty());
}
