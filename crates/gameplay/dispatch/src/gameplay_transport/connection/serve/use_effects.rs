//! Committed use effects, in their original inventory/vitals/overlay/notices order.

use super::*;

pub(super) async fn use_effects<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    outcome: UseOutcome,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    if command.command_type == COMMAND_TYPE_BED_SLEEP_INTENT
        && outcome.disposition == UseDisposition::OfflineTraining
    {
        return Err(command::disconnected(
            "use_effects.use_effects.training_handoff",
            "unavailable",
        ));
    }
    // ITEM-VIEW-1b: a committed `USE` (the chest MINT) may have changed the
    // backpack or open bags; their deltas follow the durable commit when changed.
    // A busy display read defers to the visibility cadence; writes still prove authority.
    if outcome.disposition == UseDisposition::Committed
        && let Some(view) = session.item_view.as_mut()
    {
        #[cfg(feature = "qualification-cast-evidence")]
        let result_sequence = session.sequence;
        let inventory_revision = session.admitted.continuity.item_view.inventory_revision;
        if item_use_view_refresh::refresh(
            stream,
            authority,
            session.actor,
            &mut session.admitted,
            view,
            session.container_views.as_mut(),
            &mut session.sequence,
        )
        .await
        .is_none()
        {
            return Err(command::disconnected(
                "use_effects.use_effects.inventory_refresh",
                "none",
            ));
        }
        if view.inventory_refresh_pending {
            operator_event(&format!(
                "event=use_inventory_publication_deferred command_id={} server_sequence={}",
                command.command_id, session.sequence,
            ));
        } else if session.admitted.continuity.item_view.inventory_revision != inventory_revision {
            // The USE already opened the capacity read gate. Publish the changed
            // weight with the inventory, even when map visibility cannot refresh.
            #[cfg(feature = "qualification-cast-evidence")]
            let inventory_sequence = session.sequence;
            inventory_capacity::refresh(stream, authority, session).await?;
            #[cfg(feature = "qualification-cast-evidence")]
            operator_event(&format!(
                "event=use_inventory_published command_id={} result_sequence={result_sequence} inventory_sequence={inventory_sequence} server_sequence={}",
                command.command_id, session.sequence,
            ));
        }
    }
    // ITEM-USE-1c: a committed food or potion changed the owner's vitals revision
    // (fed time or health/mana); its ACTOR_VITALS delta follows at once, as a spell's.
    let current = if outcome.disposition == UseDisposition::Committed
        && session.admitted.continuity.vitals_revision != 0
    {
        authority
            .observe_vitals(session.actor, session.admitted.game_session_id)
            .await
    } else {
        None
    };
    cooldowns::refresh(stream, authority, session).await?;
    if let Some((to, value)) =
        current.filter(|(revision, _)| *revision > session.admitted.continuity.vitals_revision)
    {
        let Some((delta_sequence, delta)) = vitals_delta(
            session.generation,
            session.sequence,
            session.admitted.continuity.vitals_revision,
            to,
            &value,
        ) else {
            return Err(command::disconnected(
                "use_effects.use_effects.vitals_delta",
                "none",
            ));
        };
        session.sequence = delta_sequence;
        session.admitted.continuity.server_sequence = session.sequence;
        if let Err(error) = write_frame(stream, &delta).await {
            return Err(command::disconnected(
                "use_effects.use_effects.write_vitals",
                format_args!("{:?}", error.kind()),
            ));
        }
        session.admitted.continuity.vitals_revision = to;
    }
    // WORLD_OBJECT_OVERLAY (domain 2, delta type 1) is Channel-global, not
    // per-connection: its "from" revision is always the committed entry's own
    // revision minus one, since `LocalObjectRuntime::attempt_use` only ever commits
    // by advancing its revision by exactly one.
    if let Some(entry) = outcome.committed {
        // MAP-WIRE-1 contract §3: a bundle World's object states are tile changes
        // of domain 17 and it commits no domain 2 entry. One committed for a session
        // that selected capability 18 has no domain 17 form: fail closed, never send
        // domain 2 or drop the state.
        if !session.overlay_served {
            return Err(command::disconnected(
                "use_effects.use_effects.overlay_domain",
                "unselected",
            ));
        }
        let (Some(delta_sequence), Some(prior_revision)) = (
            session.sequence.checked_add(1),
            entry.revision.checked_sub(1),
        ) else {
            return Err(command::disconnected(
                "use_effects.use_effects.overlay_sequence_or_revision",
                "none",
            ));
        };
        let payload = encode_world_object_overlay_delta(&entry).map_err(|error| {
            command::disconnected(
                "use_effects.use_effects.encode_overlay",
                format_args!("{error:?}"),
            )
        })?;
        let Ok(delta) = encode_state_delta(
            session.generation,
            delta_sequence,
            STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
            prior_revision,
            entry.revision,
            DELTA_TYPE_WORLD_OBJECT_OVERLAY_V1,
            &payload,
        ) else {
            return Err(command::disconnected(
                "use_effects.use_effects.overlay_delta",
                "none",
            ));
        };
        session.sequence = delta_sequence;
        session.admitted.continuity.server_sequence = session.sequence;
        if let Err(error) = write_frame(stream, &delta).await {
            return Err(command::disconnected(
                "use_effects.use_effects.write_overlay",
                format_args!("{:?}", error.kind()),
            ));
        }
        // r4122508665: only record the new overlay revision once the delta that
        // carries it has actually been transmitted.
        session.admitted.continuity.overlay_revision = entry.revision;
    }
    achievement_notices::immediate(stream, authority, session, &outcome.earned).await?;
    // W09: queued item-use status text follows its result and inventory delta immediately,
    // rather than waiting for a later movement command. The existing capability gate applies.
    tutorial_notices_transport::emit(
        stream,
        authority,
        &mut session.admitted,
        &mut session.sequence,
    )
    .await
    .ok_or_else(|| command::disconnected("use_effects.use_effects.tutorial_notice", "none"))?;
    Ok(())
}
