use super::super::{
    TestResult, client_e2e_combat_wait as combat_wait, client_e2e_runtime as support,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::world_required_capabilities::offered_for_scope;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::world_interaction::{Action, Command, Target, send};
use oteryn_gameplay_progression::regeneration::FOOD_TICK_MS;
use oteryn_protocol_oteryn::{
    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1, world_object::CAPABILITY_ITEM_USE_V1,
    world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
};

#[test]
fn client_e2e_c09_food_regenerates_vitals_and_full_refusal_preserves_the_stack() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let name =
        stringify!(client_e2e_c09_food_regenerates_vitals_and_full_refusal_preserves_the_stack);
    for full in [false, true] {
        super::potion_case(super::Case::ClientFood { full }, name)?;
    }
    Ok(())
}

pub(super) async fn eat(
    client: &mut oteryn_session::Session<tokio::io::DuplexStream>,
) -> TestResult<String> {
    let item = client
        .inventory()
        .and_then(|view| view.entries.first())
        .ok_or("food item")?;
    assert_eq!(item.count.get(), 3);
    Ok(send(
        client,
        &Command {
            target: Target::Item(item.handle),
            action: Action::Use,
            selection: None,
        },
    )
    .await?)
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    full: bool,
) -> TestResult {
    let supported = &[
        CAPABILITY_ITEM_VIEW_MOVE_V1,
        CAPABILITY_WORLD_SPATIAL_ENTITIES,
        CAPABILITY_ITEM_USE_V1,
    ];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(offered_for_scope(true, owner.active_generation), supported)
            .ok_or("food use capabilities")?;
    assert_eq!(
        admitted.continuity.selected_capabilities.as_slice(),
        supported
    );
    let actor = admitted.runtime_actor.ok_or("food actor")?;
    support::play_selected(owner, admitted, async |mut client| {
        let before = *client.actor_vitals().ok_or("initial food vitals")?;
        let stack = |client: &oteryn_session::Session<_>| {
            client
                .inventory()?
                .entries
                .first()
                .map(|item| item.count.get())
        };
        let feedback = eat(&mut client).await?;
        if full {
            assert_eq!(feedback, "Use: already full");
            assert_eq!(stack(&client), Some(3));
            assert_eq!(client.actor_vitals(), Some(&before));
        } else {
            assert_eq!(feedback, "Use: completed");
            combat_wait::for_client_state(&mut client, "food stack debit", |client| {
                stack(client) == Some(2)
            })
            .await?;
            let clock =
                super::super::srx3_native_source_cast_fixtures::NativeOwnerClock::new(owner);
            let start = owner.owner_now().get();
            {
                let mut runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                // The owner credits one second per tick even after a long clock jump.
                for tick in 1..=6 {
                    clock.set(start + tick * u64::from(FOOD_TICK_MS) * 1_000);
                    let _ = states.tick_in_environment(
                        &mut runtime,
                        owner.movement_cells(),
                        actor,
                        admitted.game_session_id,
                        owner.owner_now(),
                    );
                }
            }
            combat_wait::for_client_state(&mut client, "food regeneration vitals", |client| {
                client.actor_vitals().is_some_and(|vitals| {
                    vitals.health > before.health && vitals.mana > before.mana
                })
            })
            .await?;
        }
        Ok(())
    })
    .await
}
