//! Gruffy's interruption lasts until the last live Berrypest leaves the vat.
//! Derive it from current occupants so neither relog nor a second kill can
//! prematurely release a stored counter.
use super::VINTAGE;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};

pub fn clear_for_treading(runtime: &ChannelRuntimeV1) -> bool {
    let [left, right] = VINTAGE.vat_x;
    let [top, bottom] = VINTAGE.vat_y;
    let Ok(floor) = i16::try_from(VINTAGE.floor) else {
        return false;
    };
    let corner = MovementLocalPosition {
        x: left.into(),
        y: top.into(),
        floor,
    };
    let reach = left.abs_diff(right).max(top.abs_diff(bottom));
    runtime
        .positioned_melee_census_near([corner], reach, [])
        .is_ok_and(|actors| {
            !actors.into_iter().any(|(actor, snapshot, session)| {
                let at = snapshot.position();
                session.is_none()
                    && at.floor == floor
                    && (i32::from(left)..=i32::from(right)).contains(&at.x)
                    && (i32::from(top)..=i32::from(bottom)).contains(&at.y)
                    && runtime.matches_live_creature_identity(actor, VINTAGE.pest.as_bytes())
            })
        })
}
