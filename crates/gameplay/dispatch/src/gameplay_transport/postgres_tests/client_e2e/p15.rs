use super::super::{
    client_e2e_combat_wait as combat_wait,
    fixture::{Harness, debug, id},
    item_forge_fixtures::support::seed_items,
};
use super::TestResult;
use super::support::{self, Client, runtime as client};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, convert_vocation,
};
use crate::foundation::GameSessionId;
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{AdmittedSession, FirstEntryOutcome},
};
use client::raw_feature::loop_training as wire;
use oteryn_client_ui::training::{self as ui, Panel};
use oteryn_session::world_map::{MapDefinition, MapOrigin};
use std::sync::atomic::Ordering;

#[test]
fn client_e2e_p15_exercise_last_charge() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(support::Case::P15)
}

pub(super) async fn prepare_build(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
) -> TestResult {
    let fence =
        super::super::death_ml_loss_composed_fixtures::current_fence(owner, session).await?;
    let formula = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.training_formula())
        .ok_or("exercise training formula")?;
    let before = owner
        .root
        .read_character_build_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    let after = convert_vocation(formula, &before, "druid").map_err(debug)?;
    owner
        .root
        .commit_character_build(
            owner.character,
            owner.holder,
            fence,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(78)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before,
                after,
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    Ok(())
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
    seed_items(h, &[(80, "oteryn:item.tibia.i28555", 1, 0)]).await?;
    // Start with a historical weapon that has one charge left.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_timed_states(item_instance_id,charges,state_revision) VALUES(encode($1,'hex')::uuid,1,1)")
        .bind(id(80).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    let character = admitted.item_fence.ok_or("exercise fence")?.character_id;
    let distance = || {
        sqlx::query_as::<_, (i32, i64)>("SELECT distance_level,distance_tries FROM game_character_build_state WHERE character_id=encode($1,'hex')::uuid")
            .bind(character.as_bytes().as_slice())
            .fetch_one(&h.pool)
    };
    let trained_before = distance().await?;
    support::play_selected(owner, admitted, async |mut session| {
        let mut panel = Panel {
            selected: true,
            ..Default::default()
        };
        let weapon = support::carried_handle_by_appearance(&session, 28555)?;
        let dummy = support::map_handle(&session, 28558)?;
        let dummy_ref = support::item_ref(owner, "oteryn:item.tibia.i28558")?;
        let map = session.world_map_snapshot().ok_or("exercise map")?;
        assert!(map.tiles.iter().flat_map(|tile| &tile.items).any(|item| {
            item.origin == MapOrigin::Handle(dummy)
                && item.definition == MapDefinition::Item(dummy_ref)
        }));
        let start = |weapon: u64| {
            let mut payload = vec![8, 1];
            support::varint_field(&mut payload, 16, weapon);
            support::varint_field(&mut payload, 24, dummy.get());
            payload
        };
        assert_eq!(
            send(&mut session, &mut panel, start(u64::MAX)).await?,
            client::CommandStatus::Rejected
        );
        assert_eq!(panel.feedback, "The server refused the training request");
        assert_eq!(
            support::count(h, "SELECT count(*) FROM game_character_exercise_receipts").await?,
            0
        );

        let _clock = owner.freeze_owner_clock_for_test();
        assert_eq!(
            send(&mut session, &mut panel, start(weapon.get())).await?,
            client::CommandStatus::Accepted
        );
        assert_eq!(panel.charges, Some(1));
        assert_eq!(panel.feedback, "Exercise training is running");
        // Status drives the real checkpoint once the first exercise tick is due.
        owner
            .states
            .test_owner_time
            .fetch_add(2_000_000, Ordering::Relaxed);
        assert_eq!(
            send(&mut session, &mut panel, vec![8, 2]).await?,
            client::CommandStatus::Accepted
        );
        assert_eq!(panel.charges, Some(0));
        assert_eq!(panel.feedback, "Exercise training stopped or settled");
        let receipt: (i32, i32) = sqlx::query_as(
            "SELECT charges_before,charges_after FROM game_character_exercise_receipts",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(receipt, (1, 0));
        // The spent weapon is gone and the distance skill advanced.
        combat_wait::for_client_state(&mut session, "used-up weapon removal", |session| {
            session.inventory().is_some_and(|items| {
                items.entries.iter().all(|item| item.appearance_id != 28555)
            })
        })
        .await?;
        let lifecycle: i16 = sqlx::query_scalar(
            "SELECT lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(id(80).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(lifecycle, 2);
        let trained: (i16, i64) =
            sqlx::query_as("SELECT family,gain FROM game_character_exercise_receipts")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(trained.0, 5);
        assert!(trained.1 > 0);
        assert!(distance().await? > trained_before);
        Ok(())
    })
    .await
}

async fn send(
    session: &mut Client,
    panel: &mut Panel,
    payload: Vec<u8>,
) -> TestResult<client::CommandStatus> {
    let command = client::raw_feature::FeatureCommand {
        capability: wire::CAPABILITY_TRAINING_V1,
        kind: wire::COMMAND_TYPE_EXERCISE_TRAINING,
        payload,
    };
    assert!(ui::request(panel, command.kind));
    let result = client::raw_feature::send(session, &command).await?;
    assert!(!ui::apply(panel, &command, &result));
    Ok(result.status)
}
