use super::fixture::{Harness, id, run};
use super::{TestResult, debug, prepare_current_session};
use crate::durability::character_authority::CharacterAuthorityError;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::GameSessionId;
use oteryn_protocol_oteryn::character_info::CharacterTitle;

#[test]
fn cleansing_conqueror_uses_durable_rotten_blood_completion() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "cleansing_conqueror", false, false).await?;
        prepare_current_session(&h).await?;
        let current = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(GameSessionId::decode(&id(50)).map_err(debug)?)
            .await?
            .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let now = 1_800_000_000_000;
        let title = CharacterTitle::from_id(96).ok_or("Cleansing Conqueror catalogue entry")?;

        assert!(
            !h.root
                .refresh_character_titles(&authority, &h.node, fence, now, None, None)
                .await
                .map_err(debug)?
                .contains(&title)
        );
        assert!(matches!(
            h.root
                .select_character_title_at(&authority, &h.node, fence, Some(title), now, None)
                .await,
            Err(CharacterAuthorityError::Rejected)
        ));

        // Model a historical native completion written before this title was admitted.
        let mut historical = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *historical)
            .await?;
        sqlx::query("INSERT INTO game_character_rotten_blood(character_id,completed) VALUES(encode($1,'hex')::uuid,true)")
            .bind(fence.character_id.as_bytes().as_slice()).execute(&mut *historical).await?;
        historical.commit().await?;

        assert!(
            h.root
                .refresh_character_titles(&authority, &h.node, fence, now, None, None)
                .await
                .map_err(debug)?
                .contains(&title)
        );
        h.root
            .select_character_title_at(&authority, &h.node, fence, Some(title), now, None)
            .await
            .map_err(debug)?;
        let read = h
            .root
            .read_and_requalify_character_titles(
                &authority,
                &h.node,
                fence,
                fence.character_id,
                now,
                None,
                None,
            )
            .await
            .map_err(debug)?;
        assert!(read.earned.contains(&(title, None)));
        assert_eq!(read.selected, Some(title));
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
