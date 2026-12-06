//! Real USE and action-bar commands across a durable session release and re-entry.
use super::super::{TestResult, antidup, cyclopedia_fixtures::support::exchange};
use super::{cases, kooldown_aid, wire};
use crate::bestiary_postgres_harness::{Harness, debug, id};
use crate::content::item_ref::ItemDefinitionIndex;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{
    AdmittedSession, ControllerBinding, SessionContinuity,
};
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use oteryn_gameplay_items::concoctions::Concoction;
use oteryn_protocol_oteryn::action_bar_cooldowns::{
    self as cooldowns, CAPABILITY_ACTION_BAR_COOLDOWNS_V1, COMMAND_TYPE_ACTION_BAR_COOLDOWNS_QUERY,
};
use oteryn_protocol_oteryn::world_object::{UseDisposition, encode_use_item_intent};
use std::num::NonZeroU64;

#[test]
fn concoction_action_bar_cooldown_survives_relogin_and_expires() -> TestResult {
    super::scenario(super::Case::KooldownAid {
        query_cooldown: true,
    })
}

pub(super) async fn verify(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    actor: ExactActorRef,
    session: GameSessionId,
    index: &ItemDefinitionIndex,
) -> TestResult {
    let key = Concoction::KooldownAid.production_key();
    let revision = index.revision(key).ok_or("concoction revision")?;
    let definition = index
        .definition_ref("Item", key, revision)
        .ok_or("concoction definition reference")?
        .get();
    let store = FreshAdmissionStore::from_root(harness.root.clone());
    let current = store.current_session_at(session).await?.0;
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
    }
    let mut admitted = cases::admitted(owner, actor, session)?;
    admitted.item_fence = item_fence_of(current);
    let result = wire::exchange(
        owner,
        admitted,
        &[
            encode_use_item_intent(NonZeroU64::new(2).ok_or("bag handle")?),
            encode_use_item_intent(NonZeroU64::new(3).ok_or("concoction handle")?),
        ],
    )
    .await?;
    assert_eq!(
        result.results,
        vec![UseDisposition::Committed, UseDisposition::Committed]
    );
    assert_eq!(harness.count("game_character_concoction_effects").await?, 1);
    let mut admitted = result.retained;
    let offered = [
        OfferedCapability {
            id: 4,
            requires: &[],
        },
        OfferedCapability {
            id: 15,
            requires: &[4],
        },
        OfferedCapability {
            id: 287,
            requires: &[],
        },
        OfferedCapability {
            id: CAPABILITY_ACTION_BAR_COOLDOWNS_V1,
            requires: &[15, 287],
        },
    ];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(&offered, &[4, 15, 287, CAPABILITY_ACTION_BAR_COOLDOWNS_V1])
            .ok_or("cooldown capabilities")?;
    let after_use = remaining(owner, &mut admitted, definition).await?;

    let successor = antidup::relogin_character(
        &harness.pool,
        &harness.root,
        AdmittedSession {
            controller: Some(ControllerBinding {
                account_id: id(40),
                transport: current.current_transport().ok_or("initial controller")?,
            }),
            ..admitted
        },
        id(41),
        id(119),
    )
    .await?;
    let current = store.current_session_at(successor).await?.0;
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .remove_terminal_session(session, actor)
            .map_err(debug)?;
        let reservation = runtime.reserve_fresh_session(successor).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, successor, current.current_character_lease())
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        owner
            .states
            .spell_states
            .lock()
            .await
            .initialize(
                &runtime,
                actor,
                successor,
                crate::gameplay_transport::actor_spell::tests::FACTS,
                (0, 0),
                owner.owner_now(),
            )
            .ok_or("successor spell state")?;
        actor
    };
    admitted.continuity = SessionContinuity {
        selected_capabilities: admitted.continuity.selected_capabilities,
        ..SessionContinuity::FRESH
    };
    admitted.game_session_id = successor;
    admitted.runtime_actor = Some(actor);
    admitted.item_fence = item_fence_of(current);
    let after_reentry = remaining(owner, &mut admitted, definition).await?;
    kooldown_aid::effect_clock(harness, 86_400).await?;
    let after_expiry = remaining(owner, &mut admitted, definition).await?;
    assert!(after_use > 0, "durable cooldown immediately after use");
    assert!(after_reentry > 0, "durable cooldown after re-entry");
    assert_eq!(after_expiry, 0);
    eprintln!("POSTGRES_COMPLETED concoction action-bar cooldown and re-entry");
    Ok(())
}

async fn remaining(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    definition: u32,
) -> TestResult<u64> {
    let payload = cooldowns::encode_query(&[definition]).ok_or("encode cooldown query")?;
    let command = admitted.continuity.next_command_id;
    let (status, reply) = exchange(
        &super::WireOwner(owner),
        admitted,
        command,
        COMMAND_TYPE_ACTION_BAR_COOLDOWNS_QUERY,
        &payload,
    )
    .await?;
    assert_eq!(status, oteryn_protocol_oteryn::CommandStatus::Accepted);
    let items = cooldowns::decode_reply(&reply).ok_or("decode cooldown reply")?;
    let [item] = items.as_slice() else {
        return Err("expected one cooldown".into());
    };
    assert_eq!(item.definition, definition);
    Ok(item.remaining_ms)
}
