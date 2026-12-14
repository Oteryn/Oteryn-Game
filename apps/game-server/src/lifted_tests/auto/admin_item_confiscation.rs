use crate::admin_item_confiscation::{
    ConfiscationPreviewPolicy, PreviewFailure, preview_confiscation,
};
use oteryn_admin_contracts::{ErrorCode, Request};
use sqlx::{postgres::PgPoolOptions, types::Uuid};

const REQUEST: &str =
    include_str!("../../../../../docs/contracts/admin-control/v1/fixtures/gpo-9/request.json");

#[tokio::test]
async fn confiscation_owner_is_off_by_default_and_rejects_execute()
-> Result<(), Box<dyn std::error::Error>> {
    let pool = PgPoolOptions::new().connect_lazy("postgresql://127.0.0.1:1/gpo_9")?;
    let mut request: Request = serde_json::from_str(REQUEST)?;
    let disabled = ConfiscationPreviewPolicy::default();
    assert_eq!(
        preview_confiscation(&pool, &disabled, &request).await.err(),
        Some(PreviewFailure::NotIssued(ErrorCode::AdmUnknownOperation))
    );
    let enabled = ConfiscationPreviewPolicy {
        enabled_worlds: vec![Uuid::parse_str(
            request
                .target
                .world_id
                .as_deref()
                .ok_or("missing WorldId")?,
        )?],
    };
    request.dry_run = false;
    assert_eq!(
        preview_confiscation(&pool, &enabled, &request).await.err(),
        Some(PreviewFailure::NotIssued(ErrorCode::AdmUnknownOperation))
    );
    request.dry_run = true;
    request.actor.permission = "game.player.read".into();
    assert_eq!(
        preview_confiscation(&pool, &enabled, &request).await.err(),
        Some(PreviewFailure::NotIssued(ErrorCode::AdmForbidden))
    );
    Ok(())
}
