//! Drive the same countdown pass the serving Channel polls, with Berlin reset samples.
use super::fixture::{Harness, debug, id};
use super::{ComposedFreshAdmission, TestResult};
use crate::durability::world_reset::PlannedWorldReset;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::server_save_countdown::ServerSaveCountdownPass;
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    session: GameSessionId,
) -> TestResult {
    let other = GameSessionId::decode(&id(98)).map_err(debug)?;
    let hub = &owner.states.server_messages;
    for player in [session, other] {
        assert!(hub.join(player, 1));
    }
    let mut pass = ServerSaveCountdownPass::default();
    for (month, day, active) in [
        (3, 20, false),
        (11, 19, false),
        (11, 20, true),
        (11, 25, false),
    ] {
        let save: i64 = sqlx::query_scalar(
            "SELECT (extract(epoch FROM make_timestamptz(2026,$1,$2,10,0,0,'Europe/Berlin'))*1000)::bigint",
        ).bind(month).bind(day).fetch_one(&h.pool).await?;
        for hour in [0, 4] {
            let due = save + hour * 3_600_000_i64 - 900_000;
            let sample = |now| {
                Some(PlannedWorldReset {
                    ending_epoch: 1,
                    reset_at_unix_ms: if hour == 0 { save } else { save + 86_400_000 },
                    database_now_unix_ms: now,
                })
            };
            pass.publish(owner, sample(due - 1));
            assert_eq!(hub.take(session, 1), None);
            pass.publish(owner, sample(due));
            pass.publish(owner, sample(due));
            pass.publish(owner, sample(due + 5_000));
            for player in [session, other] {
                assert_eq!(
                    hub.take(player, 1),
                    active.then(|| ServerMessage::Warning(
                        "The darashian journey will begin in 15 minutes!".into()
                    )),
                    "month {month}, day {day}, offset {hour}"
                );
                assert_eq!(hub.take(player, 1), None);
            }
        }
    }
    for player in [session, other] {
        hub.leave(player, 1);
    }
    Ok(())
}
