//! Resolve the cross at discharge, after participants have had the charging
//! phase to move. Victims are tied to the admitted actor and session pair.
use super::super::secret_library::ChargeHit;
use super::*;

fn on_ray(origin: MovementLocalPosition, at: MovementLocalPosition) -> bool {
    let dx = origin.x.abs_diff(at.x);
    let dy = origin.y.abs_diff(at.y);
    at.floor == origin.floor
        && (dx == 0 || dy == 0)
        && (1..=FACTS.death_range).contains(&dx.max(dy))
}

impl Finale {
    pub(in super::super) fn terminal_messages(&mut self) {
        self.messages.extend(FACTS.defeat);
    }

    pub(in super::super) fn take_hits(&mut self) -> Vec<ChargeHit> {
        std::mem::take(&mut self.hits)
    }

    pub(super) fn change_form(
        &mut self,
        phase: &NativePhaseOwner,
        runtime: &mut ChannelRuntimeV1,
        boss: ExactActorRef,
        now: u64,
        mut draw: impl FnMut(u32) -> u32,
    ) -> Result<(), CarrierError> {
        let (form, until) = *self.scourge_form.get_or_insert((
            ScourgeForm::Vulnerable,
            now.saturating_add(super::super::secret_library::LIBRARY.vulnerable_us),
        ));
        if now < until {
            return Ok(());
        }
        let (next, duration) = form.next();
        let origin = runtime.read_actor_position(boss)?.position();
        let floor = if matches!(next, ScourgeForm::Charging) {
            Some(runtime.companion_policy(SCOURGE)?.maximum_health)
        } else {
            None
        };
        runtime.set_encounter_damage_floor(boss, floor)?;
        runtime.set_encounter_reflection(
            boss,
            if matches!(next, ScourgeForm::Reflective) {
                FACTS.reflection
            } else {
                0
            },
        )?;
        self.scourge_form = Some((next, now.saturating_add(duration)));
        match next {
            ScourgeForm::Reflective => self.messages.push(FACTS.reflective),
            ScourgeForm::Charging => self.messages.push(FACTS.charging),
            ScourgeForm::Vulnerable => {
                let [low, high] = FACTS.death_damage;
                let amount = low + draw(high - low + 1).min(high - low);
                for &(actor, session) in &phase.participants {
                    if runtime.player_control_facts(actor, session).is_ok()
                        && runtime
                            .read_actor_position(actor)
                            .is_ok_and(|p| on_ray(origin, p.position()))
                    {
                        self.hits.push(ChargeHit {
                            actor,
                            session,
                            amount,
                            boss,
                            until,
                        });
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn charge_cross_stops_at_seven_and_excludes_diagonals() {
        let origin = POSITIONS[5];
        for (x, y) in [(0, 1), (0, -1), (1, 0), (-1, 0)] {
            let tile = |distance| MovementLocalPosition {
                x: origin.x + x * distance,
                y: origin.y + y * distance,
                ..origin
            };
            assert!(on_ray(origin, tile(1)));
            assert!(on_ray(origin, tile(7)));
            assert!(!on_ray(origin, tile(8)));
            assert!(!on_ray(
                origin,
                MovementLocalPosition {
                    floor: origin.floor + 1,
                    ..tile(1)
                }
            ));
        }
        assert!(!on_ray(origin, origin));
        assert!(!on_ray(
            origin,
            MovementLocalPosition {
                x: origin.x + 1,
                y: origin.y + 1,
                ..origin
            }
        ));
    }
}
