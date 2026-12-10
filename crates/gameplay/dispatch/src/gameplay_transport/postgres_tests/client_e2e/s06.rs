//! A selected outfit changes the rendered look and stale changes leave it in place.
use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::{
    appearance as wire,
    raw_feature::{self, FeatureCommand},
};

#[test]
fn outfit_change_projects_visible_colours_and_refuses_stale_edit_postgres() -> TestResult {
    support::scenario(Case::S06)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("appearance actor")?;
    let colours = [1, 2, 3, 4];
    let outfit = support::with_client(
        owner,
        admitted,
        oteryn_protocol_oteryn::CharacterId::decode(&id(41)).map_err(debug)?,
        async |mut client| {
            let snapshot = client
                .admission_snapshot(wire::STATE_DOMAIN_APPEARANCE)
                .ok_or("appearance snapshot")?;
            let catalogue = wire::Snapshot::decode(&snapshot.payload)
                .map_err(debug)?
                .catalogue;
            let outfit = catalogue.outfits.first().ok_or("starter outfit")?;
            let change = wire::Change {
                context: catalogue.context,
                expected_root_revision: catalogue.root_revision,
                prior: catalogue.selected,
                content_revision: "content-1".into(),
                selection: wire::Selection {
                    outfit_key: outfit.key.clone(),
                    colours,
                    addons: 0,
                    mount_key: None,
                },
            };
            let command = FeatureCommand {
                capability: wire::CAPABILITY_APPEARANCE_V1,
                kind: wire::COMMAND_TYPE_APPEARANCE_CHANGE,
                payload: change.encode().map_err(debug)?,
            };
            let reply = raw_feature::send(&mut client, &command).await?;
            assert_eq!(
                wire::ChangeResult::decode(&reply.payload).map_err(debug)?,
                wire::ChangeResult::Committed(catalogue.root_revision + 1)
            );
            let stale = raw_feature::send(&mut client, &command).await?;
            assert_eq!(
                wire::ChangeResult::decode(&stale.payload).map_err(debug)?,
                wire::ChangeResult::Rejected
            );
            client
                .service_liveness(std::time::Duration::from_millis(300))
                .await?;
            let visible = client
                .visible_appearances()
                .into_iter()
                .find(|view| view.entity.entity.identity == actor.placement_identity())
                .ok_or("visible actor")?;
            assert_eq!(
                visible.look,
                Some(wire::Look::Outfit {
                    look_type: outfit.look_type,
                    colours,
                    addons: 0
                })
            );
            Ok(outfit.key.clone())
        },
    )
    .await?;
    let row: (String, Vec<i32>) = sqlx::query_as("SELECT outfit_key,colours FROM game_character_appearance WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(row, (outfit, colours.map(i32::from).to_vec()));
    Ok(())
}
