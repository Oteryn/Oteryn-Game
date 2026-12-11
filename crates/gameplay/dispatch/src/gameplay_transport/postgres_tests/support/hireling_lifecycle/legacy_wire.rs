//! New command220 actions use the real stream. Losing that stream refuses
//! resumed input, while old native receipts preserve their original answers.

use super::{
    HIRELING_LAMP_KEY, Harness, ReconciledCharacterAuthority, RewardClaimInboxMintOutput,
    TestResult, TypedDefinitionRef, debug, id,
};

use crate::foundation::ExactActorRef;

use crate::gameplay_transport::ComposedFreshAdmission;

use crate::gameplay_transport::connection::{AdmittedSession, FreshAdmissionAuthority};

use oteryn_protocol_oteryn::{CommandStatus, hireling as wire};

pub(super) struct Replay {
    initial: AdmittedSession,
    records: Vec<Recorded>,
    hireling: [u8; 16],
    actor: ExactActorRef,
}

struct Recorded {
    admitted: AdmittedSession,
    request: wire::Request,
    answer: bool,
}

pub(super) async fn scenario(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    actor: ExactActorRef,
) -> TestResult<Replay> {
    let summon = seed_lamp(h, authority, owner, admitted, actor).await?;
    let hireling = id(141);
    let initial = admitted;
    let mut records = Vec::new();
    for (request, expected) in original_requests(summon) {
        let original = admitted;
        let answer = command(owner, &mut admitted, request)
            .await
            .map_err(|error| format!("legacy initial sequence: {error}"))?;
        assert_eq!(answer, expected, "native command220 action {request:?}");
        records.push(Recorded {
            admitted: original,
            request,
            answer,
        });
    }
    assert_state(h, owner, &admitted, actor, hireling, false, 1, 1, 2).await?;
    // Every fresh transition, including resummoning, is admitted before the
    // owner loses its real SessionCommands. No new direct command follows loss.
    for (request, expected) in [
        (wire::Request::Query, false),
        (summon, true),
        (wire::Request::Query, true),
    ] {
        let original = admitted;
        let answer = command(owner, &mut admitted, request).await?;
        assert_eq!(answer, expected);
        records.push(Recorded {
            admitted: original,
            request,
            answer,
        });
    }
    assert_state(h, owner, &admitted, actor, hireling, true, 2, 0, 3).await?;
    Ok(Replay {
        initial,
        records,
        hireling,
        actor,
    })
}

pub(super) async fn client_scenario(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    actor: ExactActorRef,
) -> TestResult {
    use crate::durability::house_hireling::HirelingLampInput;
    use crate::gameplay_transport::AdmissionRetryBudget;
    use oteryn_client_ui::hireling::{HirelingPanel, Intent, apply_result, panel_text, request};
    use oteryn_protocol_oteryn::hireling::management::{Refusal, Reply};
    use oteryn_dev_client::client_runtime::hireling;

    let identity = id(141);
    let summon = seed_lamp(h, authority, owner, admitted, actor).await?;
    let wire::Request::Summon { x, y, floor } = summon else {
        return Err("summon target".into());
    };
    let first = admitted.continuity.next_command_id;
    let binding = crate::durability::house_hireling::legacy_query_binding();
    super::super::source_boss_handoff_fixtures::with_client_peer(owner, admitted, async |mut peer| {
        assert!(peer.world_object_overlay().is_empty());
        let mut panel = HirelingPanel {
            selected: peer.is_selected(wire::CAPABILITY_HIRELING_V1),
            target: Some((x, y, floor)),
            ..Default::default()
        };
        for (intent, active, feedback) in [
            (Intent::Refresh, false, "Banker hireling: dismissed"),
            (Intent::Summon, true, "Banker hireling: summoned"),
            (Intent::Refresh, true, "Banker hireling: summoned"),
        ] {
            let command = request(&mut panel, intent).ok_or("hireling control")?;
            let result = hireling::send(&mut peer, &command).await?;
            assert_eq!(result.status, CommandStatus::Accepted);
            assert!(apply_result(&mut panel, &result));
            assert_eq!(panel.active, Some(active));
            assert!(panel_text(&panel).starts_with(feedback));
            assert_eq!(super::active(h, identity).await?, active);
        }
        let refused_id = peer.next_command_id();
        panel.target = Some((0, 0, floor));
        let command = request(&mut panel, Intent::Summon).ok_or("remote summon request")?;
        let result = hireling::send(&mut peer, &command).await?;
        assert_eq!((result.status, result.active), (CommandStatus::Accepted, Some(false)));
        assert!(!apply_result(&mut panel, &result));
        assert_eq!(panel.active, Some(true));
        assert_eq!(panel.feedback, Some("The server refused the hireling request"));
        let fence = admitted.item_fence.ok_or("legacy wire House fence")?;
        let refused_binding = HirelingLampInput::LegacySummon { x: 0, y: 0, floor: -floor }.binding();
        let refused = AdmissionRetryBudget::for_root(&admitted.game_session_id, &h.root)
            .retry_command_guard(async || {
                owner.root.read_hireling_bound_receipt(
                    authority, fence, refused_id, refused_binding,
                ).await
            })
            .await?;
        assert_eq!(refused, Some(Reply::Refused(Refusal::Conflict)));
        assert_state(h, owner, &admitted, actor, identity, true, 1, 0, 1).await?;

        let command = request(&mut panel, Intent::Dismiss).ok_or("dismiss hireling control")?;
        let result = hireling::send(&mut peer, &command).await?;
        assert_eq!((result.status, result.active), (CommandStatus::Accepted, Some(false)));
        assert!(apply_result(&mut panel, &result));
        assert_eq!(panel.active, Some(false));
        assert!(panel_text(&panel).starts_with("Banker hireling: dismissed"));
        assert_state(h, owner, &admitted, actor, identity, false, 1, 1, 2).await?;
        let reads: Vec<String> = sqlx::query_scalar(
            "SELECT command_id::text FROM game_house_hireling_receipts WHERE game_session_id=encode($1,'hex')::uuid AND request_binding=$2 ORDER BY command_id",
        ).bind(admitted.game_session_id.as_bytes().as_slice()).bind(binding.as_slice())
            .fetch_all(&h.pool).await?;
        assert_eq!(reads, [first.to_string(), (first + 2).to_string()]);
        Ok(())
    }).await?;
    Ok(())
}

/// A new owner cannot admit the started stream from its counters. Retry only
/// the already-executed native commands, each with its exact original identity.
pub(super) async fn replay_after_ingress_loss(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    saved: Replay,
) -> TestResult<Replay> {
    retry_recorded(h, owner, &saved).await?;
    Ok(saved)
}

/// The old Dismiss answer must not return the lamp placed by a later command.
pub(super) async fn replay_on_second_owner(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    saved: Replay,
) -> TestResult {
    retry_recorded(h, owner, &saved).await
}

async fn retry_recorded(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    saved: &Replay,
) -> TestResult {
    super::wire::assert_started_ingress_lost(
        owner,
        saved.initial,
        wire::COMMAND_TYPE_HIRELING,
        &wire::Request::Query.encode(),
    )
    .await?;
    assert_state(
        h,
        owner,
        &saved.initial,
        saved.actor,
        saved.hireling,
        true,
        2,
        0,
        3,
    )
    .await?;
    for recorded in &saved.records {
        let actual = owner
            .hireling(
                recorded.admitted,
                recorded.admitted.continuity.next_command_id,
                recorded.request,
            )
            .await
            .ok_or("original command220 native retry")?;
        assert_eq!(
            actual,
            recorded.answer,
            "original {request:?} keeps its recorded answer after later resummoning",
            request = recorded.request
        );
        assert_state(
            h,
            owner,
            &saved.initial,
            saved.actor,
            saved.hireling,
            true,
            2,
            0,
            3,
        )
        .await?;
    }
    Ok(())
}

fn original_requests(summon: wire::Request) -> [(wire::Request, bool); 5] {
    [
        (wire::Request::Query, false),
        (summon, true),
        (wire::Request::Query, true),
        (wire::Request::Dismiss, false),
        (wire::Request::Query, false),
    ]
}

async fn command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    request: wire::Request,
) -> TestResult<bool> {
    let (status, answer) = super::wire::exchange(
        owner,
        admitted,
        wire::COMMAND_TYPE_HIRELING,
        &request.encode(),
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    match answer.as_slice() {
        [0] => Ok(false),
        [1] => Ok(true),
        _ => Err("bounded command220 answer".into()),
    }
}

#[allow(clippy::too_many_arguments)]
async fn assert_state(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    actor: ExactActorRef,
    hireling: [u8; 16],
    active: bool,
    uses: i64,
    inbox: i64,
    transitions: i64,
) -> TestResult {
    assert_eq!(super::active(h, hireling).await?, active);
    assert_eq!(
        super::uses(h).await?,
        uses,
        "old Summon never burns another lamp"
    );
    assert_eq!(
        super::inbox_count(h).await?,
        inbox,
        "old Dismiss never mints another lamp"
    );
    let actual: i64 = sqlx::query_scalar("SELECT count(*) FROM game_hireling_lamp_transitions WHERE hireling_id=encode($1,'hex')::uuid")
        .bind(hireling.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(actual, transitions);
    let entities = owner
        .runtime
        .lock()
        .await
        .house_hireling_entities(actor, admitted.game_session_id)
        .map_err(debug)?;
    assert_eq!(
        entities.len(),
        usize::from(active),
        "NPC projection follows current custody, not replayed booleans"
    );
    Ok(())
}

pub(super) async fn seed_lamp(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    actor: ExactActorRef,
) -> TestResult<wire::Request> {
    let current = admitted.item_fence.ok_or("legacy wire House fence")?;
    let hireling = id(141);
    let lamp = id(142);
    let definition = {
        let runtime = owner.runtime.lock().await;
        let index = crate::gameplay_transport::item_ref_admission::pinned_index(
            &runtime,
            owner.active_generation,
        )
        .ok_or("native item index")?;
        TypedDefinitionRef {
            family: "Item".into(),
            production_key: HIRELING_LAMP_KEY.into(),
            revision_ref: index
                .revision(HIRELING_LAMP_KEY)
                .ok_or("canonical lamp")?
                .into(),
        }
    };
    let native = owner
        .active_generation
        .and_then(crate::content::ActiveGeneration::native_gameplay)
        .ok_or("native gameplay")?;
    let item = crate::gameplay_transport::item_ref_admission::generation_inbox_item_facts(
        native,
        &definition,
    )
    .map_err(debug)?;
    let source = super::inbox_source(current, admitted.channel_id, 101, 143, vec![lamp])?;
    let mut mint = super::mint_request(vec![RewardClaimInboxMintOutput {
        source_line: 0,
        item,
        quantity: 1,
        key_number: None,
    }]);
    mint.claim = definition;
    super::native_mint(h, authority, current, &source, mint).await?;
    super::seed_identity(h, hireling, lamp).await?;
    let state = owner
        .runtime
        .lock()
        .await
        .house_actor_state(actor, admitted.game_session_id)
        .map_err(debug)?;
    let summon = wire::Request::Summon {
        x: u16::try_from(state.position.x)?,
        y: u16::try_from(state.position.y)?,
        floor: i8::try_from(state.position.floor)?,
    };
    Ok(summon)
}
