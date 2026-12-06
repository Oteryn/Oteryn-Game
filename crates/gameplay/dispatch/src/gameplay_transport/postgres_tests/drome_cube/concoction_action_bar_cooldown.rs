//! Action-bar cooldown across real USE, terminal logout, fresh admission and expiry.
use super::kooldown_aid::{armed, effect_clock, install};
use super::*;
use crate::durability::item_use::concoction::kooldown_aid::KOOLDOWN_AID_KEY;
use oteryn_protocol_oteryn::world_object::encode_use_item_intent;
use std::num::NonZeroU64;

#[test]
fn concoction_action_bar_cooldown_survives_relogin_and_expires() -> TestResult {
    scenario(Case::ActionBarCooldown)
}

pub(super) async fn action_bar(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    actor: ExactActorRef,
    session: GameSessionId,
    index: &ItemDefinitionIndex,
) -> TestResult {
    use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
    use oteryn_protocol_oteryn::action_bar_cooldowns::CAPABILITY_ACTION_BAR_COOLDOWNS_V1;

    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::gameplay_transport::connection::admit_frame;

    let (current, _) = FreshAdmissionStore::from_root(harness.root.clone())
        .current_session_at(session)
        .await?;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(actor, session, current.current_character_lease())
        .map_err(debug)?;
    let mut admitted = cases::admitted(owner, actor, session)?;
    admitted.item_fence = Some(fence);
    let transport = current.current_transport().ok_or("initial controller")?;
    let definition = index
        .definition_ref(
            "Item",
            KOOLDOWN_AID_KEY,
            index
                .revision(KOOLDOWN_AID_KEY)
                .ok_or("concoction revision")?,
        )
        .ok_or("concoction wire reference")?;
    install(owner, actor, session, armed(owner.owner_now())?).await?;
    let wire::Exchange {
        results, retained, ..
    } = wire::exchange(
        owner,
        admitted,
        &[
            encode_use_item_intent(NonZeroU64::new(2).ok_or("bag handle")?),
            encode_use_item_intent(NonZeroU64::new(3).ok_or("concoction handle")?),
        ],
    )
    .await?;
    assert_eq!(results, [UseDisposition::Committed; 2]);
    assert_eq!(harness.count("game_character_concoction_effects").await?, 1);
    admitted = retained;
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
    let selected =
        SelectedCapabilities::select(&offered, &[4, 15, 287, CAPABILITY_ACTION_BAR_COOLDOWNS_V1])
            .ok_or("action-bar capabilities")?;
    let mut query_admission = admitted;
    query_admission.continuity.selected_capabilities = selected;
    let duration = wire::item_cooldown(owner, query_admission, definition).await?;
    assert!(
        duration > 1000,
        "expected a durable cooldown after USE, got {duration} ms"
    );

    // Use the durable logout transition and retire the old runtime actor before entry.
    // The position and condition saves are covered by the logout fixtures.
    let account = crate::gameplay_transport::canonical_uuid(&id(40));
    let store = FreshAdmissionStore::from_root(harness.root.clone());
    let released = store
        .release_logout_session(session, &account, transport)
        .await?;
    assert!(
        matches!(
            released,
            crate::durability::fresh_admission::ExpiredLossReleaseV1::Released { .. }
        ),
        "{released:?}"
    );
    owner
        .runtime
        .lock()
        .await
        .remove_terminal_session(session, actor)
        .map_err(debug)?;
    let (terminal, _) = store.current_session_at(session).await?;
    assert_eq!(
        terminal.session_state(),
        crate::foundation::GameSessionState::Terminal
    );
    let token = super::super::house_transfer_fixtures::RecoverySource::fresh_token(91)?;
    let frame = oteryn_protocol_oteryn::encode_client_bootstrap(
        &oteryn_protocol_oteryn::ClientBootstrapValue {
            schema_revision: 1,
            character_id: crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                .map_err(debug)?,
            admission_material: token.as_bytes(),
            client_build_id: "concoction-action-bar",
            supported_capabilities: &[],
        },
    )
    .map_err(debug)?;
    let (mut server, _client) = tokio::io::duplex(1 << 20);
    admitted = admit_frame(&mut server, &frame, owner, &ActionBarFreshIds)
        .await
        .map_err(debug)?;
    assert_ne!(admitted.game_session_id, session);
    assert!(
        matches!(
            admitted.first_entry,
            FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
        ),
        "fresh first entry: {:?}",
        admitted.first_entry
    );
    let fresh_fence = admitted.item_fence.ok_or("fresh item fence")?;
    assert!(fresh_fence.character_lease_generation > fence.character_lease_generation);
    // The entry-room fixture bootstraps without a bundle map. Exercise the existing bundle
    // capability on the newly admitted actor, as on the first connection.
    admitted.continuity.selected_capabilities = selected;
    let after_reentry = wire::item_cooldown(owner, admitted, definition).await?;
    assert!((1001..=duration).contains(&after_reentry));
    effect_clock(harness, 86_400).await?;
    assert_eq!(wire::item_cooldown(owner, admitted, definition).await?, 0);
    eprintln!("POSTGRES_CASE_COMPLETED concoction action-bar use, re-entry and expiry");
    Ok(())
}

struct ActionBarFreshIds;

impl crate::gameplay_transport::connection::ConnectionIdentifiers for ActionBarFreshIds {
    fn game_session_id(&self) -> Option<GameSessionId> {
        GameSessionId::decode(&id(91)).ok()
    }

    fn transport_ref(&self) -> Option<crate::foundation::AuthenticatedTransportRefV1> {
        crate::foundation::AuthenticatedTransportRefV1::decode(&[91; 16]).ok()
    }
}
