//! Core part of `gameplay_transport::source_death::prepare_reward`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::content::prepare_death_reward::prepare_death_reward;
use crate::domain::appearance::AppearanceContent;
use crate::domain::appearance::EarnedCosmetic;
use crate::domain::appearance::UnlockFact;
use crate::durability::character_progression::ExperienceRewardOccurrence;
use oteryn_gameplay_entities::carrier::native_source_death::PrepareDeathPlayer;
use oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrepareReward {
    pub players: Vec<(PrepareDeathPlayer, ExperienceRewardOccurrence)>,
    actors: Vec<ExactActorRef>,
}

impl PrepareReward {
    pub fn capture(
        runtime: &mut ChannelRuntimeV1,
        native: &crate::content::native_gameplay::NativeGameplayState,
        begin: &SourceCreatureDeathSeal,
        event: &crate::content::QualifiedNativeDeathEvent,
    ) -> Result<Option<Self>, ()> {
        let Some(rule) = prepare_death_reward(begin.definition_key()).filter(|rule| {
            rule.event == event.name() && rule.source_sha256 == event.source_sha256()
        }) else {
            return Ok(None);
        };
        let mut players = Vec::new();
        let mut actors = Vec::new();
        if !begin.prepare_players().is_empty() {
            if native.cosmetics().is_none_or(|cosmetics| {
                cosmetics.earned_unlock(
                    rule.outfit_grant,
                    rule.outfit_provenance,
                    EarnedCosmetic::Outfit(rule.outfit),
                ) != UnlockFact::Compatible
            }) {
                return Err(());
            }
            crate::combat::project_fixed_one_creature_death(
                &mut runtime.borrow_combat_death(),
                begin.actor(),
            )
            .map_err(|_| ())?;
            for player in begin.prepare_players() {
                let (occurrence, _) = runtime
                    .borrow_combat_death()
                    .party_reward_occurrence(begin.actor(), player.lease.character_id())
                    .map_err(|_| ())?;
                players.push((
                    *player,
                    ExperienceRewardOccurrence::from_bytes(occurrence).map_err(|_| ())?,
                ));
                // An already departed player still exists in the immutable cohort,
                // but cannot take a physical action reservation.
                if runtime.present_player_lease(player.actor).ok()
                    == Some((player.session, player.lease))
                {
                    actors.push(player.actor);
                }
            }
        }
        Ok(Some(Self { players, actors }))
    }

    pub fn actors(&self) -> &[ExactActorRef] {
        &self.actors
    }
}
