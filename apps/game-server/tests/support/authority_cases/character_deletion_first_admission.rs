use super::*;
use crate::bestiary_postgres_harness::{debug, runtime};
use durability::admission_authority_guards::AdmissionGuardStore;
use durability::character_authority::ReconciledCharacterAuthority;
use durability::fresh_admission::FreshAdmissionStore;
use foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
};
use foundation::fresh_admission_durability::FreshAdmissionDurableOutcomeV1;
use foundation::{AuthenticatedTransportRefV1, GameSessionId};
use gameplay_transport::composed_test_owner::fresh_fixture::fresh::Source;
use gameplay_transport::composed_test_owner::{
    ProgressionBinding, ProgressionDurable, ProgressionRounds, bind_character_progression,
};
use native_admission_source::account_characters::{Availability, encode_snapshot};
use native_admission_source::character_commands::{CREATE_COMMAND, Decision, Input};
use oteryn_gameplay_content::content::character_progression_content::CharacterProgressionContent;
use serde_json::Value;

const PROGRESSION: &[u8] =
    include_bytes!("../../../../../rulesets/character/experience/native-section.json");
const AUTHORITY: &str = "oteryn:character-authority:primary";

#[test]
fn portal_deletion_before_and_after_first_admission_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            runtime()
                .and_then(|runtime| {
                    runtime.block_on(async {
                        for admit_first in [false, true] {
                            let db = Database::create(admin.clone(), "deletion_entry").await?;
                            let result = exercise(&db, admit_first).await;
                            let cleanup = db.cleanup().await;
                            result.and(cleanup)?;
                        }
                        Ok(())
                    })
                })
                .map_err(|error| error.to_string())
        })?
        .join()
        .unwrap_or_else(|failure| std::panic::resume_unwind(failure))
        .map_err(Into::into)
}

async fn exercise(db: &Database, admit_first: bool) -> TestResult {
    let root = DurabilityRoot::connect_test_runtime(&db.url)?;
    assert!(root.maintain_ready_once().await?);
    let pool = sqlx::PgPool::connect(&db.url).await?;
    let retained = tempfile::tempdir_in(fence_parent())?;
    let recovery = CharacterRecoveryStore::open(retained.path(), "character-primary", "game-ops")
        .map_err(debug)?;
    {
        let fresh = recovery.authorize_fresh_store(id(11), 100).map_err(debug)?;
        root.admit_fresh_character_recovery(&fresh)
            .await
            .map_err(debug)?;
    }
    let seal = recovery.seal_current().map_err(debug)?;
    let authority = root.open_character_authority(&seal).await.map_err(debug)?;
    let node = register(&root, 1, None).await?;
    initialize_s2(&root, &node).await?;
    assign_world(&pool, &root, &node, 42, 43).await?;
    configure(
        &pool,
        ["profile-1", "ruleset-1", "content-1", "newhaven-starter-r1"],
    )
    .await?;
    allow(&root, &node, 40).await?;
    let now = now_secs()?;
    let account = uuid(id(40));
    let mut source = Source::new(now)?;
    let mut readiness = Source::new(now)?;
    readiness
        .rows
        .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
    root.publish_runtime_readiness(
        &node,
        &AdmissionAuthorityPublicationV1::prepare(&readiness, now).map_err(debug)?,
    )
    .await
    .map_err(debug)?;

    let creation = 61;
    let raw = create_intent(
        creation,
        40,
        42,
        u64::from(creation),
        &name_for(creation),
        (now - 1, now + 120),
    );
    let receipt = committed(
        root.decide_character_command(
            &authority,
            &node,
            AUTHORITY,
            CREATE_COMMAND,
            &uuid(id(creation)),
            Input::Intent(raw.as_bytes()),
        )
        .await,
        CREATE_COMMAND,
    )?;
    let character = receipt["character_id"]
        .as_str()
        .ok_or("missing character ID")?;
    assert!(!sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT FROM game_character_progression_state WHERE character_id=$1::uuid)")
            .bind(character).fetch_one(&pool).await?);

    source.current.character_id = foundation::CharacterId::decode(
        &sqlx::query_scalar::<_, Vec<u8>>("SELECT uuid_send($1::uuid)")
            .bind(character)
            .fetch_one(&pool)
            .await?,
    )
    .map_err(debug)?;
    for row in &mut source.rows {
        if matches!(row.key, AdmissionAuthorityGuardKeyV1::Character(_)) {
            row.key = AdmissionAuthorityGuardKeyV1::Character(source.current.character_id);
        }
    }
    if admit_first {
        admit(&root, &authority, &node, &source, character, creation, 1).await?;
    }

    let deletion = uuid(id(creation + 1));
    let mut scheduled = None;
    for (offset, command, variant) in [
        (1, "ScheduleCharacterDeletion", "PLATFORM_USER_DELETE"),
        (2, "CancelCharacterDeletion", "PLATFORM_USER_CANCEL_DELETE"),
    ] {
        let operation = uuid(id(creation + offset));
        let listed = u64::from(creation + offset);
        let binding = if offset == 2 {
            format!(r#""deletion_operation_id":"{deletion}","#)
        } else {
            String::new()
        };
        let raw = format!(
            r#"{{"contract_version":2,"command":"{command}","variant":"{variant}","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"{listed}","operation_id":"{operation}","character_id":"{character}","account_id":"{account}","expected_character_revision":"{offset}",{binding}"issued_at_source":"{now}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,
            uuid(id(creation + offset + 20)),
            now + 300
        );
        let receipt = committed(
            root.decide_character_service(
                &authority,
                &node,
                AUTHORITY,
                (command, &operation, listed),
                Input::Intent(raw.as_bytes()),
            )
            .await,
            command,
        )?;
        assert_eq!(receipt["character_revision"], (offset + 1).to_string());
        let snapshot = root
            .next_account_characters_snapshot(&authority)
            .await
            .map_err(debug)?
            .ok_or("missing account characters export after deletion state change")?;
        assert_eq!(snapshot.account_id, account);
        assert_eq!(snapshot.characters.len(), 1);
        assert_eq!(snapshot.characters[0].character_id, character);
        let pair = (snapshot.projection_epoch, snapshot.projection_revision);
        let wire: Value =
            serde_json::from_str(&encode_snapshot(AUTHORITY, &snapshot).map_err(debug)?)?;
        if let Some(previous) = scheduled {
            assert!(
                pair > previous,
                "restore export {pair:?} must succeed schedule export {previous:?}"
            );
            assert_eq!(snapshot.characters[0].availability, Availability::Available);
            assert_eq!(wire["characters"][0]["availability"], "AVAILABLE");
            eprintln!(
                "DELFIX-1 previously_admitted={admit_first}: schedule {previous:?}, restore {pair:?} AVAILABLE"
            );
        } else {
            assert_eq!(
                snapshot.characters[0].availability,
                Availability::Unavailable
            );
            scheduled = Some(pair);
        }
        root.clear_account_characters(&authority, &account, pair.0, pair.1)
            .await
            .map_err(debug)?;
    }

    drop(authority);
    let authority = root.open_character_authority(&seal).await.map_err(debug)?;
    if !admit_first {
        admit(&root, &authority, &node, &source, character, creation, 3).await?;
    }
    let revisions: (i64, i64, i64) = sqlx::query_as(
            "SELECT r.character_revision::bigint, p.character_revision::bigint,
                (SELECT count(*) FROM game_bazaar_xp_revision_chain c WHERE c.character_id=r.character_id)
             FROM game_character_roots r JOIN game_character_progression_state p USING(character_id)
             WHERE r.character_id=$1::uuid AND r.lifecycle=1 AND p.level=1 AND p.total_experience=0",
        ).bind(character).fetch_one(&pool).await?;
    assert_eq!(revisions, (3, 3, 2));
    eprintln!("PG_ASSERT DELFIX-1 previously_admitted={admit_first} root=3 progression=3 chain=2");
    Ok(())
}

fn committed(decision: Decision, command: &str) -> TestResult<Value> {
    match decision {
        Decision::Publish {
            receipt,
            result_code,
        } if result_code == "CHAR_CMD_OK" => {
            let receipt: Value = serde_json::from_slice(&receipt)?;
            assert_eq!(receipt["outcome"], "COMMITTED", "{command}");
            Ok(receipt)
        }
        decision => Err(format!("{command}: expected COMMITTED, got {decision:?}").into()),
    }
}

async fn admit(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    source: &Source,
    character: &str,
    tag: u8,
    revision: u64,
) -> TestResult {
    let mut rows = Source::new(source.now)?;
    rows.rows = source
        .rows
        .iter()
        .filter(|row| !matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)))
        .cloned()
        .collect();
    AdmissionGuardStore::from_root(root.clone())
        .publish(&AdmissionAuthorityPublicationV1::prepare(&rows, source.now).map_err(debug)?)
        .await
        .map_err(debug)?;
    let session = GameSessionId::decode(&id(tag)).map_err(debug)?;
    let transport = AuthenticatedTransportRefV1::decode(&[tag; 16]).map_err(debug)?;
    let request = source.request_with_nonce(
        session,
        transport,
        Some((&source.current.account_id, character)),
        now_secs()?,
        Some([tag; 32]),
    )?;
    let store = FreshAdmissionStore::from_root(root.clone());
    let outcome = store.commit(&request).await?;
    assert!(
        matches!(outcome, FreshAdmissionDurableOutcomeV1::Committed(_)),
        "{outcome:?}"
    );
    let fence = root
        .read_current_gameplay_fence(authority, session)
        .await
        .map_err(debug)?
        .ok_or("missing gameplay fence")?;
    assert_eq!(fence.expected_character_revision.get(), revision);
    let content = CharacterProgressionContent::decode(PROGRESSION)?;
    let binding = bind_character_progression(
        ProgressionDurable {
            root,
            character: authority,
            holder: node,
        },
        |profile, ruleset, revision| content.policy_for(profile, ruleset, revision).ok(),
        || async { Ok(Some(fence)) },
        ProgressionRounds {
            attempts: 1,
            backoff: std::time::Duration::ZERO,
        },
    )
    .await;
    assert!(matches!(binding, ProgressionBinding::Bound(_)));
    store
        .release_logout_session(session, &source.current.account_id, transport)
        .await?;
    Ok(())
}
