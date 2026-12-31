//! Advance announcements only after publication. A retried spawn cannot
//! announce a second breach or duplicate an already published group.
use super::*;

impl Finale {
    pub(in super::super) fn take_messages(&mut self) -> Vec<Key> {
        std::mem::take(&mut self.messages)
    }

    // Both brothers share one prerequisite, so they open a single wing.
    fn wing(&self) -> usize {
        let gates = [
            FACTS.the_spellstealer.1,
            FACTS.the_scion_of_havoc.1,
            FACTS.brother_chill.1,
            FACTS.the_devourer_of_secrets.1,
            FACTS.scourge_after,
        ];
        gates.iter().take_while(|&&gate| gate < self.gate).count()
    }

    pub(super) fn raid_started(&mut self) {
        let wing = self.wing();
        self.messages.push(FACTS.raids[wing]);
    }

    pub(super) fn breach(
        &mut self,
        phase: &mut NativePhaseOwner,
        runtime: &mut ChannelRuntimeV1,
        map_admits: impl Fn(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
    ) -> Result<(), CarrierError> {
        let roles: Vec<_> = phase.pending().map(|(i, _)| i).collect();
        for index in roles {
            let preferred = POSITIONS[index];
            let at = if index == 5 && !map_admits(runtime, preferred) {
                room(FACTS.fallback)
            } else {
                preferred
            };
            if index == 4 {
                // Reserve all four books with the boss under one carrier snapshot.
                let count = FACTS.books.1;
                let key = FACTS.books.0;
                let hp = runtime.companion_policy(key)?.maximum_health;
                let mut cells = Vec::new();
                let [(west, north), (east, south)] = FACTS.bounds;
                for y in north..=south {
                    for x in west..=east {
                        let p = room((x, y));
                        if p != at && map_admits(runtime, p) {
                            cells.push((x.abs_diff(at.x).max(y.abs_diff(at.y)), y, x));
                        }
                    }
                }
                if cells.len() < count {
                    return Err(CarrierError::PlanConflict);
                }
                cells.sort_unstable();
                let books: Vec<_> = cells
                    .into_iter()
                    .take(count)
                    .map(|(_, y, x)| (key, hp, room((x, y))))
                    .collect();
                let carrier = runtime.encounter_parts().0.clone();
                let born = runtime.commit_quest_creature_spawn(&books)?;
                if let Err(error) = phase.spawn_role(runtime, index, at, &[], None, &map_admits) {
                    *runtime.encounter_parts_mut().0 = carrier;
                    return Err(error);
                }
                self.raids.extend(born);
            } else {
                phase.spawn_role(runtime, index, at, &[], None, &map_admits)?;
            }
        }
        self.messages.push(FACTS.breaches[self.wing()]);
        Ok(())
    }
}
