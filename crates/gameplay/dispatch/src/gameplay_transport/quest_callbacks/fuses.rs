//! Items that a lever puts down and that blow up where the players pushed them, such as the
//! barrels of the Dangerous Depths. They live in Channel memory: a restart removes them and the
//! player pulls the lever again.
use super::*;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::fuses::Fuses;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::fuses::{Fuse, Stage};
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::fuses::SECOND_US;
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::fuses::{
    square, take_where_it_is,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn light_fuse(
        &self,
        callback: &Callback,
        actor: ExactActorRef,
        command: UseCommand,
    ) {
        self.quests().light_fuse(callback, actor, command);
    }

    /// Called by the source owner cycle; bounded by the burning items and the waiting scripts.
    pub(in crate::gameplay_transport) async fn burn_fuses(&self) {
        self.refresh_harm_wards().await;
        self.run_due_scripts().await;
        let now = self.owner_now().get();
        let due = match self.states.quest_callbacks.fuses.lock() {
            Ok(fuses) if !fuses.0.is_empty() => fuses.due(now),
            _ => return,
        };
        let Some(map) = self.bundle_map() else { return };
        for (key, fuse) in due {
            let (stage, due_us) = match &fuse.stage {
                Stage::Burning => self.ignite(map, key, &fuse, now),
                Stage::Lit => (self.blow_up(map, key, &fuse), now),
                Stage::Owed { room, tries } => (
                    self.pay_blast(&fuse, room, *tries).await,
                    now.saturating_add(SECOND_US),
                ),
            };
            if let Ok(mut fuses) = self.states.quest_callbacks.fuses.lock() {
                fuses.next(key, stage, due_us);
            }
        }
    }

    fn ignite(&self, map: &BundleMap, key: u64, fuse: &Fuse, now: u64) -> (Option<Stage>, u64) {
        self.quests().ignite(map, key, fuse, now)
    }

    fn blow_up(&self, map: &BundleMap, key: u64, fuse: &Fuse) -> Option<Stage> {
        self.quests().blow_up(map, key, fuse)
    }

    async fn pay_blast(&self, fuse: &Fuse, room: &str, tries: u8) -> Option<Stage> {
        self.quests().pay_blast(fuse, room, tries).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gameplay_transport::actor_spell::tests::runtime_with_player;

    #[test]
    fn a_player_has_one_burning_item_and_a_credit_ends() -> Result<(), Box<dyn std::error::Error>> {
        let (_, actor, session) = runtime_with_player(0x75);
        let (_, _, other) = runtime_with_player(0x76);
        let mut fuses = Fuses::default();
        assert!(fuses.accepts(session));
        fuses.0.insert(
            7,
            Fuse {
                row: "row".into(),
                actor,
                session,
                command: CommandRef::new(
                    session,
                    CommandId::new(1).map_err(|error| format!("{error:?}"))?,
                ),
                stage: Stage::Burning,
                due_us: 120,
            },
        );
        assert!(!fuses.accepts(session));
        assert!(fuses.accepts(other));
        assert!(fuses.due(119).is_empty());
        assert_eq!(fuses.due(120).len(), 1);
        fuses.next(7, Some(Stage::Lit), 122);
        assert!(!fuses.accepts(session));
        assert!(fuses.due(121).is_empty());
        let owed = Stage::Owed {
            room: "room".into(),
            tries: 0,
        };
        fuses.next(7, Some(owed), 122);
        assert!(fuses.accepts(session), "the lever works again");
        fuses.next(7, None, 122);
        assert!(fuses.0.is_empty());
        Ok(())
    }

    #[test]
    fn a_push_during_the_blast_moves_the_blast() {
        let from = TilePos {
            x: 100,
            y: 100,
            floor: -14,
        };
        let to = TilePos { x: 101, ..from };
        let place = std::cell::Cell::new(Some(from));
        let taken = take_where_it_is(
            || place.get(),
            |at| {
                if at == from {
                    // The push wins this race.
                    place.set(Some(to));
                    return false;
                }
                place.get() == Some(at)
            },
        );
        assert_eq!(taken, Some(to));
        assert_eq!(take_where_it_is(|| None, |_| true), None);
    }

    #[test]
    fn the_blast_covers_thirteen_by_thirteen_tiles() {
        let centre = TilePos {
            x: 33880,
            y: 32064,
            floor: -14,
        };
        let tiles: std::collections::BTreeSet<_> = square(centre, 6).collect();
        assert_eq!(tiles.len(), 169);
        assert!(tiles.contains(&TilePos { x: 33886, ..centre }));
        assert!(!tiles.contains(&TilePos { x: 33887, ..centre }));
    }
}
