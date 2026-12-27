//! A paid, cooldown-guarded timestamp is a repeatable entitlement rather than an item MINT.
use super::{RewardCallback, StateCondition, StateMutation};

// Read the original station callbacks independently of the plan under review.
#[allow(clippy::expect_used)]
static RENTALS: std::sync::LazyLock<[RewardCallback; 2]> = std::sync::LazyLock::new(|| {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Station {
        schema: u8,
        #[serde(rename = "tracks")]
        _tracks: serde::de::IgnoredAny,
        callbacks: [RewardCallback; 2],
    }
    let station: Station = serde_json::from_str(include_str!(
        "../../../../../../content/quests/npc-callbacks/horse-station.json"
    ))
    .expect("invalid horse station");
    assert_eq!(station.schema, 1);
    assert!(
        station
            .callbacks
            .iter()
            .all(|row| row.achievement.is_some())
    );
    station.callbacks
});

#[test]
fn loads_rental_achievements() {
    for key in crate::quest::authored_bindings::HORSE_RENTAL_CALLBACKS {
        assert!(RENTALS.iter().any(|row| row.key.as_str() == key));
    }
}

pub(super) fn guarded(callback: &RewardCallback) -> bool {
    let [stamp] = callback.state_ops.as_slice() else {
        return false;
    };
    callback.fee.is_some()
        && !callback.completes
        && callback.storage.is_empty()
        && callback.take.is_empty()
        && callback.present.is_empty()
        && callback.give.is_none()
        && callback.outfit.is_none()
        && callback.outfits.is_empty()
        && (callback.achievement.is_none()
            || (crate::quest::authored_bindings::HORSE_RENTAL_CALLBACKS
                .contains(&callback.key.as_str())
                && RENTALS
                    .iter()
                    .any(|row| row.key == callback.key && row.achievement == callback.achievement)))
        && callback.achievement_progress.is_empty()
        && callback.participants.is_empty()
        && callback.map_mark.is_none()
        && callback.carried_item.is_none()
        && callback.carried_target.is_none()
        && callback.peer_requires.is_none()
        && callback.creature_target.is_none()
        && stamp.valid()
        && matches!(&stamp.from, StateCondition::ElapsedAtLeast { seconds } if *seconds > 0)
        && matches!(&stamp.effect, StateMutation::SetNow)
}
