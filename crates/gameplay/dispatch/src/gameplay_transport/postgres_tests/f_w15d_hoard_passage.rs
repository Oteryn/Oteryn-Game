use super::f_w15d_dread_lord::run_hoard;
use super::fixture::{Harness, debug};
use super::quest_world_callbacks_fixtures::{literal_uses, local, wire};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::map::view::placement_key;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, WorldObjectTarget, decode_use_result,
    encode_use_intent,
};

#[test]
fn f_w15d_hoard_reentry_refuses_before_the_first_paid_passage() -> TestResult {
    run_hoard(
        "f_w15d_hoard_reentry_refuses_before_the_first_paid_passage",
        3,
    )
}

#[test]
fn f_w15d_hoard_reentry_after_the_ring_preserves_durable_progress() -> TestResult {
    run_hoard(
        "f_w15d_hoard_reentry_after_the_ring_preserves_durable_progress",
        5,
    )
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    route: &Callback,
    stage: i64,
) -> TestResult {
    // https://tibia.fandom.com/wiki/Twenty_Miles_Beneath_the_Sea_Quest/Spoiler
    // The cursed-gold offering precedes access to Brandon's ring chamber.
    let source = literal_uses::position((33424, 31894, -15));
    let destination = literal_uses::position((33422, 31897, -15));
    assert_eq!(route.selector.position, Some(source));
    assert_eq!(route.teleport, Some(destination));
    let [guard] = route.storage.as_slice() else {
        return Err("expected one hoard passage guard".into());
    };
    assert_eq!((guard.minimum, guard.maximum), (4, 5));
    assert!(route.is_read_only());
    const REFUSAL: &str = "You need cursed gold.";
    assert_eq!(route.failure_message.as_deref(), Some(REFUSAL));
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[(guard.track.clone(), stage)],
        152,
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    owner
        .states
        .chat
        .admit(admitted.game_session_id, "Traveller", owner.owner_now());
    let fence = admitted.item_fence.ok_or("hoard item fence")?;
    let actor = admitted.runtime_actor.ok_or("hoard actor")?;
    let position = || async {
        Ok::<_, Box<dyn std::error::Error>>(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
        )
    };
    let origin = local(literal_uses::position((33423, 31894, -15)));
    assert_eq!(position().await?, origin);
    let read_quest = || async {
        owner
            .root
            .read_character_quest_state(owner.character, fence.character_id)
            .await
            .map_err(debug)
    };
    let before = read_quest().await?;
    let counts = || async {
        sqlx::query_as::<_, (i64, i64)>(
            "SELECT (SELECT count(*) FROM game_character_quest_receipts), \
             (SELECT count(*) FROM game_quest_callback_consumptions)",
        )
        .fetch_one(&h.pool)
        .await
    };
    let before_counts = counts().await?;
    let key = placement_key(
        crate::map::overlay::TilePos {
            x: source.x,
            y: source.y,
            floor: source.floor,
        },
        1,
    )
    .ok_or("hoard placement")?;
    let mut placement = owner
        .bundle_map()
        .ok_or("hoard map")?
        .overlay
        .base()
        .digest()
        .to_vec();
    placement.extend_from_slice(&key.to_be_bytes());

    let command_id = admitted.continuity.next_command_id;
    let payload = encode_use_intent(&WorldObjectTarget {
        placement,
        expected_revision: 0,
    })
    .map_err(debug)?;
    let reply = wire(
        owner,
        admitted,
        command_id,
        COMMAND_TYPE_USE_INTENT,
        payload,
    )
    .await?;
    let result = decode_use_result(&reply).map_err(debug)?;
    let entered = stage == 5;
    assert_eq!(
        result,
        if entered {
            UseDisposition::Committed
        } else {
            UseDisposition::Rejected
        }
    );
    assert_eq!(
        position().await?,
        if entered { local(destination) } else { origin }
    );
    assert_eq!(read_quest().await?, before);
    assert_eq!(counts().await?, before_counts);
    let feedback = owner.states.chat.drain(admitted.game_session_id);
    assert_eq!(feedback.iter().filter(|line| matches!(
        line, oteryn_protocol_oteryn::chat::ChatLine::Private { text, .. } if text == REFUSAL
    )).count(), usize::from(!entered));
    Ok(())
}
