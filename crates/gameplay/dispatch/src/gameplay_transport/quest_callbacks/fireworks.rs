//! The show of a special firework after its receipt took the rocket (Crystal 201189f8
//! data-global/scripts/actions/other/special_firework_rocket.lua:149-186). It is a picture
//! only and lives in Channel memory: a restart ends it.
use super::*;
use oteryn_gameplay_items::novelty_items::NoveltyEffects;
#[cfg(test)]
use oteryn_gameplay_items::novelty_items::special_firework;

#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::fireworks::Firework;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::fireworks::Fireworks;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) fn light_firework(&self, effects: &NoveltyEffects) {
        self.quests().light_firework(effects);
    }

    pub(in crate::gameplay_transport) fn show_fireworks(&self) {
        self.quests().show_fireworks();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rocket_burns_ten_seconds_and_then_opens_once() -> Result<(), &'static str> {
        let at = TilePos {
            x: 100,
            y: 100,
            floor: -7,
        };
        let mut fireworks = Fireworks::default();
        fireworks.burning.push(Firework {
            at,
            rocket: special_firework(37_455).ok_or("ghostly fireworks")?,
            item: Some(1),
            due_us: 10_000_000,
        });
        assert!(fireworks.open(9_999_999, || 0).is_empty());
        assert_eq!(fireworks.next_due_us(), Some(10_000_000));
        assert_eq!(fireworks.open(10_000_000, || 0).len(), 1);
        assert!(fireworks.open(10_000_000, || 0).is_empty());
        assert!(fireworks.due_effects(10_199_999).is_empty());
        let first = fireworks.due_effects(10_200_000);
        assert_eq!(first.len(), 1);
        assert!(
            first
                .iter()
                .all(|effect| effect.at == at && effect.id == 206)
        );
        assert_eq!(fireworks.due_effects(10_500_000).len(), 36);
        assert_eq!(fireworks.next_due_us(), None);
        Ok(())
    }
}
