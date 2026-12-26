//! Source-qualified Item7178 roots in the pinned native map.
//! Stable IDs are append-only: never reorder or reuse an existing entry.
//! Position and top-level ordinal identify a map object, not a Creature.
use super::{QuestRefusal, Snapshot};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SealTarget {
    pub position: (u16, u16, i8),
    pub ordinal: u8,
}

pub const TARGET_COUNT: u16 = 198;

type SealIdentity = ((u16, u16, i8), u8);

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue<'a> {
    #[serde(rename = "source")]
    _source: &'a str,
    seals: Vec<SealIdentity>,
}

// A malformed embedded catalogue is a build defect.
#[allow(clippy::expect_used)]
static CATALOGUE: std::sync::LazyLock<Catalogue<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/ice-islands-seals.json"
    ))
    .expect("invalid embedded ice-islands-seals catalogue")
});

pub fn target(seal: u16) -> Option<SealTarget> {
    CATALOGUE
        .seals
        .get(usize::from(seal))
        .map(|&(position, ordinal)| SealTarget { position, ordinal })
}

/// Facts must come from the current retained map owner. This pure lookup does
/// not establish ownership, current appearance, range or permission to mutate.
pub fn paint_target(
    target: SealTarget,
    appearance: u16,
    snapshot: Snapshot,
) -> Result<Snapshot, QuestRefusal> {
    let index = CATALOGUE
        .seals
        .iter()
        .position(|&(position, ordinal)| target.position == position && target.ordinal == ordinal)
        .ok_or(QuestRefusal::NotSupported)?;
    let index = u16::try_from(index).map_err(|_| QuestRefusal::NotSupported)?;
    if super::callbacks::appearance(index) != Some(appearance) {
        return Err(QuestRefusal::NotSupported);
    }
    super::paint(index, snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_seal_identity_requires_exact_floor_ordinal_and_appearance() -> Result<(), QuestRefusal>
    {
        let before = Snapshot {
            questline: 8,
            targets: 0,
            mission04: 1,
        };
        let first = target(0).ok_or(QuestRefusal::NotSupported)?;
        assert_eq!(
            first,
            SealTarget {
                position: (31964, 31203, -7),
                ordinal: 2
            }
        );
        assert!(paint_target(first, 7178, before).is_ok());
        for wrong in [
            SealTarget {
                position: (31964, 31203, -8),
                ..first
            },
            SealTarget {
                ordinal: 1,
                ..first
            },
            SealTarget {
                position: (1, 1, -7),
                ..first
            },
        ] {
            assert_eq!(
                paint_target(wrong, 7178, before),
                Err(QuestRefusal::NotSupported)
            );
        }
        for appearance in [0, 7177, 7252] {
            assert_eq!(
                paint_target(first, appearance, before),
                Err(QuestRefusal::NotSupported)
            );
        }
        assert!(target(TARGET_COUNT).is_none());
        Ok(())
    }

    #[test]
    fn distinct_source_objects_drive_the_same_three_track_planner() -> Result<(), QuestRefusal> {
        let mut state = Snapshot {
            questline: 8,
            targets: 0,
            mission04: 1,
        };
        for seal in [0, 63, 197] {
            let object = target(seal).ok_or(QuestRefusal::NotSupported)?;
            state = paint_target(object, 7178, state)?;
            assert!(paint_target(object, 7178, state).is_err());
        }
        assert_eq!((state.questline, state.mission04), (9, 2));
        assert_eq!(state.targets, 1 | (64 << 16) | (198 << 32));
        Ok(())
    }

    #[test]
    fn source_map_ids_are_unique_and_bounded() {
        let identities = CATALOGUE
            .seals
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(identities.len(), usize::from(TARGET_COUNT));
        assert_eq!(CATALOGUE.seals.len(), usize::from(TARGET_COUNT));
        assert!(CATALOGUE.seals.iter().all(|(_, ordinal)| *ordinal < 5));
    }
}
