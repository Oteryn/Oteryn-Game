//! Core part of `gameplay_transport::world_login_info`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::gameplay_transport::AdmissionOwners;
use oteryn_protocol_oteryn::daily_boost::login as wire;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn read_world_login_information(&self, id: [u8; 16]) -> Option<wire::WorldInfo> {
        let world = {
            let runtime = self.runtime.lock().await;
            runtime.owner_fence().ok()?;
            let world = runtime.binding().world_id();
            if world.as_bytes() != &id {
                return None;
            }
            world
        };
        let bundle = self.bundle_map().map(|map| map.overlay.base().digest());
        let info = self
            .root
            .read_world_login_info(world, bundle, self.reset_epoch)
            .await
            .ok()?;
        let boost = info.boost.and_then(|boost| {
            if boost.effective_from >= boost.effective_until {
                return None;
            }
            let native = self.active_generation?.native_gameplay()?;
            let race = |key: String| {
                let policy = native
                    .policies()
                    .policies()
                    .iter()
                    .find(|policy| policy.definition_key == key)?;
                let artwork = if let Some(look_type) = policy.outfit_appearance() {
                    wire::Artwork::Outfit { look_type }
                } else {
                    let look_type = policy.object_look_type.filter(|look| *look > 0)?;
                    wire::Artwork::Item { look_type }
                };
                Some(wire::Race {
                    key,
                    name: policy.display_name.clone(),
                    artwork,
                })
            };
            Some(wire::Boost {
                reset_epoch: boost.reset_epoch,
                effective_from: boost.effective_from,
                effective_until: boost.effective_until,
                creature: race(boost.creature_key)?,
                boss: race(boost.boss_key)?,
            })
        });
        Some(wire::WorldInfo {
            players_online: info.players_online,
            boost,
        })
    }
}

/// The two boosted lines of a login (Crystal login.lua:57-58).
fn boosted_lines(creature: &str, boss: &str) -> [String; 2] {
    [
        format!(
            "Today's boosted creature: {creature}.\nBoosted creatures yield more experience points, \
             carry more loot than usual, and respawn at a faster rate."
        ),
        format!(
            "Today's boosted boss: {boss}.\nBoosted bosses contain more loot and count more kills \
             for your Bosstiary."
        ),
    ]
}

impl AdmissionOwners<'_, '_, '_> {
    /// Tells a player who logged in which creature and boss are boosted today.
    pub async fn push_boosted_lines(&self, session: crate::foundation::GameSessionId) {
        let Some(native) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
        else {
            return;
        };
        let name = |key: &str| {
            native
                .policies()
                .policies()
                .iter()
                .find(|policy| policy.definition_key == key)
                .map(|policy| policy.display_name.as_str())
        };
        let lines = {
            let runtime = self.runtime.lock().await;
            runtime
                .daily_boost()
                .and_then(|boost| Some(boosted_lines(name(&boost.creature)?, name(&boost.boss)?)))
        };
        for line in lines.iter().flatten() {
            self.states.chat.push_system_feedback(session, line);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_login_names_the_boosted_creature_and_boss() {
        let [creature, boss] = super::boosted_lines("Rat", "Ferumbras");
        assert_eq!(
            creature,
            "Today's boosted creature: Rat.\nBoosted creatures yield more experience points, carry \
             more loot than usual, and respawn at a faster rate."
        );
        assert_eq!(
            boss,
            "Today's boosted boss: Ferumbras.\nBoosted bosses contain more loot and count more \
             kills for your Bosstiary."
        );
    }
}
