use oteryn_gameplay_social_rules::egress::{LineClass, drop_rank};
use oteryn_gameplay_social_rules::guild::{GuildDeadlineJob, GuildState, VICE_DEFICIT_GRACE_MS};
use oteryn_gameplay_social_rules::premium_snapshot::{canonical_uuid, uuid_v7};
use oteryn_gameplay_social_rules::relay::{RelayError, channel_name};
use oteryn_gameplay_social_rules::shared_experience::{
    SHARED_EXPERIENCE_ACTIVITY_MICROS, SharedExperienceActivity,
    SharedExperienceActivityObservation, committed_shared_experience_activity,
    record_shared_experience_activity, shared_experience_active,
};
use oteryn_gameplay_social_rules::spam::YellGate;
use oteryn_simulation_determinism::SemanticTimeMicros;

#[test]
fn chat_queue_drops_room_lines_before_local_and_private_lines() {
    let room = drop_rank(LineClass::Room);
    let local = drop_rank(LineClass::Local);
    let private = drop_rank(LineClass::Private);
    assert!(room > local && local > private);
    assert_eq!(drop_rank(LineClass::Dropped), private);
}

#[test]
fn guild_deadline_jobs_keep_distinct_reason_codes_and_strict_expiry() {
    let (formation, vice) = (GuildDeadlineJob::Formation, GuildDeadlineJob::ViceDeficit);
    assert_eq!((formation.code(), vice.code()), (1, 2));
    let deadline = 123;
    assert!(!formation.due(GuildState::Forming, deadline, None, deadline));
    assert!(formation.due(GuildState::Forming, deadline, None, deadline + 1));
    assert!(!formation.due(GuildState::Active, deadline, None, deadline + 1));
    let since = 456;
    let boundary = since + VICE_DEFICIT_GRACE_MS;
    assert!(!vice.due(GuildState::Active, deadline, Some(since), boundary));
    assert!(vice.due(GuildState::Active, deadline, Some(since), boundary + 1));
    assert!(!vice.due(GuildState::Active, deadline, None, boundary + 1));
    assert!(!vice.due(GuildState::Disbanding, deadline, Some(since), boundary + 1));
}

#[test]
fn premium_account_ids_are_canonical_lowercase_rfc_uuid_v7_text() {
    let bytes = [
        0x01, 0xab, 0xcd, 0xef, 0x23, 0x45, 0x76, 0x89, 0xab, 0xcd, 0xef, 0x01, 0x23, 0x45, 0x67,
        0x89,
    ];
    let canonical = canonical_uuid(bytes);
    assert_eq!(canonical, "01abcdef-2345-7689-abcd-ef0123456789");
    assert!(uuid_v7(&canonical));
    for invalid in [
        "01ABCDEF-2345-7689-abcd-ef0123456789",
        "01abcdef-2345-4689-abcd-ef0123456789",
        "01abcdef-2345-7689-cbcd-ef0123456789",
        "01abcdeg-2345-7689-abcd-ef0123456789",
        "01abcdef2345-7689-abcd-ef0123456789",
    ] {
        assert!(!uuid_v7(invalid), "{invalid}");
    }
}

#[test]
fn invalid_relay_world_reports_a_channel_naming_refusal() {
    let refused = channel_name("01abcdef-2345-4689-abcd-ef0123456789");
    assert_eq!(refused, Err(RelayError::BadChannel));
    assert_eq!(
        refused.err().map(|error| error.to_string()).as_deref(),
        Some("chat relay World id cannot name a channel")
    );
}

#[test]
fn shared_experience_keeps_the_latest_event_for_the_current_character_lease()
-> Result<(), &'static str> {
    let character = [1; 16];
    let mut activity = None;
    let at = SemanticTimeMicros::from_micros(20);
    let newest = SharedExperienceActivity {
        character,
        lease_generation: 3,
        at,
    };
    assert!(record_shared_experience_activity(&mut activity, newest));
    let earlier = SemanticTimeMicros::from_micros(19);
    assert!(!record_shared_experience_activity(
        &mut activity,
        SharedExperienceActivity {
            at: earlier,
            ..newest
        },
    ));
    let retained = activity.ok_or("latest activity was lost")?;
    let boundary = SemanticTimeMicros::from_micros(20 + SHARED_EXPERIENCE_ACTIVITY_MICROS);
    let observation = committed_shared_experience_activity(retained, &character, 3, boundary);
    assert_eq!(
        observation,
        Some(SharedExperienceActivityObservation {
            original_event_at: at,
            observed_at: boundary
        })
    );
    assert!(observation.is_some_and(shared_experience_active));
    let beyond = SemanticTimeMicros::from_micros(21 + SHARED_EXPERIENCE_ACTIVITY_MICROS);
    assert!(
        committed_shared_experience_activity(retained, &character, 3, beyond)
            .is_some_and(|event| !shared_experience_active(event))
    );
    assert_eq!(
        committed_shared_experience_activity(retained, &[2; 16], 3, boundary),
        None
    );
    assert_eq!(
        committed_shared_experience_activity(retained, &character, 4, boundary),
        None
    );
    assert_eq!(
        committed_shared_experience_activity(retained, &character, 3, earlier),
        None
    );
    Ok(())
}

#[test]
fn room_chat_and_private_messages_use_distinct_level_and_premium_rules() {
    let beginner = YellGate {
        level: 1,
        premium_current: false,
    };
    let premium_beginner = YellGate {
        premium_current: true,
        ..beginner
    };
    assert!(beginner.allows_room(true));
    assert!(!beginner.allows_room(false));
    assert!(premium_beginner.allows_room(false));
    assert!(!premium_beginner.allows_private());

    let free = |level| YellGate {
        level,
        premium_current: false,
    };
    assert!(!free(19).allows_room(false));
    assert!(free(20).allows_room(false));
    assert!(!free(2).allows_private());
    assert!(free(3).allows_private());
}
