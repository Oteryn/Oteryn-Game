//! The physical quest writer joins World barrier progress to the selected
//! inventory debit. Personal eligibility uses the same quest receipt ledger.
use super::{CounterKind, Credit, CreditAuthority, CreditEvent, CreditOutcome};
use crate::durability::{DurabilityError, quest_state::QuestCause};
use crate::foundation::{CharacterId, RuntimeScopeRefV1};
use oteryn_gameplay_quests::quest::nimmersatt;
use sqlx::{Postgres, Transaction};

#[derive(Clone, Copy)]
pub(crate) enum Action {
    Hit,
    Supply,
    Claim,
}

pub(crate) struct Binding {
    kind: CounterKind,
    quest: &'static str,
    hit: &'static str,
    supply: &'static str,
    claim: &'static str,
}

const BINDINGS: [Binding; 1] = [Binding {
    kind: CounterKind::Nimmersatt,
    quest: nimmersatt::QUEST,
    hit: nimmersatt::WALL,
    supply: nimmersatt::SNOW,
    claim: nimmersatt::CLAIM,
}];

impl Binding {
    pub(crate) fn for_callback(key: &str) -> Option<(&'static Self, Action)> {
        BINDINGS.iter().find_map(|binding| {
            let action = if key == binding.hit {
                Action::Hit
            } else if key == binding.supply {
                Action::Supply
            } else if key == binding.claim {
                Action::Claim
            } else {
                return None;
            };
            Some((binding, action))
        })
    }

    pub(crate) async fn settle(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        authority: &CreditAuthority,
        character: CharacterId,
        action: Action,
        cause: QuestCause,
    ) -> Result<bool, DurabilityError> {
        let QuestCause::Use(command) = cause else {
            return Ok(false);
        };
        let world = authority.scope.world_id();
        let epoch = authority.epoch;
        let kind = self.kind;
        if !matches!(authority.scope, RuntimeScopeRefV1::Channel { .. })
            || !oteryn_gameplay_world_change::owner::counter_admitted(kind)
        {
            return Ok(false);
        }
        let Some(keyed_day) = super::super::load(tx, world, epoch).await? else {
            return Ok(false);
        };
        if matches!(action, Action::Hit) {
            let mut occurrence = command.game_session_id().as_bytes().to_vec();
            occurrence.extend_from_slice(&command.command_id().get().to_be_bytes());
            return Ok(matches!(
                super::credit(
                    tx,
                    authority,
                    &CreditEvent {
                        source_kind: 2,
                        occurrence,
                        credits: vec![(kind, Credit::BreachHit)],
                        counter_generations: keyed_day.counter_generations,
                        occurred_at_ms: 0,
                        character: Some(character),
                    },
                )
                .await?,
                CreditOutcome::Applied { .. }
            ));
        }

        // The enclosing writer holds the Character root; lock the World phase in
        // that same order as credit(). The mint and receipt become visible together.
        let state = super::states(tx, world, true).await?[kind.index()];
        let required = if matches!(action, Action::Claim) {
            2
        } else {
            1
        };
        if state.epoch != epoch || state.stage != required || !authority.current(tx).await? {
            return Ok(false);
        }
        let (receipt, prerequisite) = match action {
            Action::Claim => (self.claim, Some(self.hit)),
            Action::Supply => (self.supply, None),
            Action::Hit => return Ok(false),
        };
        let (settled, eligible): (bool, bool) = sqlx::query_as(
            "SELECT EXISTS(SELECT 1 FROM game_character_event_quest_progress
            WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
              AND reset_epoch=$3::text::numeric AND quest_key=$6 AND transition_key=$4),
            ($5::text IS NULL OR EXISTS(SELECT 1 FROM game_character_event_quest_progress
            WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
              AND reset_epoch=$3::text::numeric AND quest_key=$6 AND transition_key=$5))",
        )
        .bind(character.as_bytes().as_slice())
        .bind(world.as_bytes().as_slice())
        .bind(epoch.to_string())
        .bind(receipt)
        .bind(prerequisite)
        .bind(self.quest)
        .fetch_one(&mut **tx)
        .await?;
        Ok(eligible && !settled)
    }
}
