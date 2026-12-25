//! M03 and C11: another owner keeps the durability holder when a fresh cast reads its fence. The
//! client does not send a refused cast again, so the read waits for its turn and the cast is made.
use super::TestResult;
use super::add0023_cast_fixtures::{self, Case};
use super::fixture::debug;
use super::house_transfer_fixtures::hold_holder;
use crate::durability::DurabilityRoot;
use crate::gameplay_transport::HOLDER_TICKET_REGISTERED;
use crate::gameplay_transport::actor_spell::native_combat_cast::NativeCastDispatch;
use crate::gameplay_transport::spell_access_facts::UnavailableAccessOwner;
use oteryn_protocol_oteryn::actor_spell;
use std::{sync::Arc, time::Duration};

#[test]
fn a_fresh_cast_waits_for_a_busy_holder_before_it_reads_its_fence() -> TestResult {
    add0023_cast_fixtures::scenario(Case::Refused, async |h, owner, admitted, spell, _| {
        let actor = admitted.runtime_actor.ok_or("caster")?;
        let session = admitted.game_session_id;
        let intent = actor_spell::SpellCastIntent {
            spell,
            aim_at_target: true,
            target: actor_spell::SpellTarget::Position(actor_spell::SpellTargetPosition {
                x: 2,
                y: 12,
                // This direct call is past the wire projection: it takes the world floor.
                floor: -7,
            }),
        };
        h.root.await_ready().await.map_err(debug)?;
        assert!(
            owner.ensure_source_map_initialized().await,
            "source map before the holder is taken"
        );
        h.root.await_ready().await.map_err(debug)?;

        let held = hold_holder(&h.root, Duration::from_millis(500))?;
        let registered = Arc::new(tokio::sync::Notify::new());
        let cast = DurabilityRoot::with_holder_owner(HOLDER_TICKET_REGISTERED.scope(
            Arc::clone(&registered),
            owner.cast_native_combat(
                actor,
                session,
                admitted.continuity.next_command_id,
                &intent,
                &UnavailableAccessOwner,
            ),
        ));
        let mut cast = std::pin::pin!(cast);
        tokio::select! {
            dispatch = &mut cast => {
                return Err(format!("the cast ended while the holder was busy: {dispatch:?}").into());
            }
            () = registered.notified() => {}
        }
        assert!(
            owner.runtime.try_lock().is_ok()
                && owner.states.spell_states.try_lock().is_ok()
                && owner.spell_lane.try_observe_read_fence().is_some(),
            "a waiting cast must leave the Channel and the spell lane to other players"
        );
        let dispatch = cast.await;
        held.await?.map_err(debug)?;
        assert!(
            matches!(&dispatch, NativeCastDispatch::Outcome(outcome)
                if outcome.disposition == actor_spell::SpellCastDisposition::Cast),
            "{dispatch:?}"
        );
        let damage: Vec<i32> =
            sqlx::query_scalar("SELECT damage FROM game_character_pvp_harm ORDER BY ordinal")
                .fetch_all(&h.pool)
                .await?;
        assert!(
            matches!(damage.as_slice(), [damage] if *damage > 0),
            "one cast deals its damage once: {damage:?}"
        );
        eprintln!("POSTGRES_CASE_COMPLETED native_cast_fence_busy_holder");
        Ok(())
    })
}
