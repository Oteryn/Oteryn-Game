//! Items that a lever puts down and that blow up where the players pushed them, such as the
//! barrels of the Dangerous Depths. They live in Channel memory: a restart removes them and the
//! player pulls the lever again.
use super::*;

#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::fuses::Fuse;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::fuses::Fuses;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::fuses::Stage;
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::fuses::{
    square, take_where_it_is,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn burn_fuses(&self) {
        self.quests().burn_fuses().await;
    }
}

#[cfg(test)]
impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(in crate::gameplay_transport) fn owe_blast_for_test(
        &self,
        arg1: (ExactActorRef, GameSessionId),
        command: CommandRef,
        arg3: (&str, Position),
    ) {
        self.quests().owe_blast_for_test(arg1, command, arg3);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gameplay_transport::actor_spell::tests::runtime_with_player;

    #[test]
    fn a_player_has_one_burning_item() -> Result<(), Box<dyn std::error::Error>> {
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
        fuses.next(7, None, 122);
        assert!(fuses.0.is_empty());
        assert!(fuses.accepts(session), "the lever works again");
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
