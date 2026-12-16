use oteryn_client_runtime::combat::{CombatCommand, run_combat};
use oteryn_client_runtime::spell::{ActionBar, SpellFeedback, cast_selected};
use oteryn_session::{
    Admission, CharacterId, CommandStatus, Session, SessionEvent, SpellCastDisposition, read_frame,
    write_frame,
};
use std::{num::NonZeroU32, time::Duration};
use tokio::io::DuplexStream;

// This case uses only the framing and runtime helpers from the item-action fixture.
#[allow(dead_code)]
#[path = "support/world_item_actions.rs"]
mod wire;
use wire::{BoxError, envelope, field, message, scalar};

const SPELL: NonZeroU32 = NonZeroU32::MIN;
const INITIAL_VITALS: &[u8] = &[8, 80, 16, 100, 24, 100, 32, 100];
const PAID_VITALS: &[u8] = &[8, 95, 16, 100, 24, 80, 32, 100];
// C04 capture format from game-server's client_row_c04. Exura's spell and healing
// group each have 1000 ms (https://tibia.fandom.com/wiki/Light_Healing).
const CAST_COOLDOWNS: &[u8] = &[
    34, 7, 8, 1, 16, 1, 24, 232, 7, 34, 7, 8, 2, 16, 2, 24, 232, 7,
];
const RECONNECT_COOLDOWNS: &[u8] = &[
    8, 226, 9, 34, 7, 8, 1, 16, 1, 24, 208, 15, 34, 7, 8, 2, 16, 2, 24, 208, 15,
];

#[test]
fn indexed_cast_releases_the_exchange_and_reconnect_preserves_the_countdown() -> Result<(), BoxError>
{
    wire::run(|| async { tokio::time::timeout(Duration::from_secs(5), replay()).await? })
}

async fn replay() -> Result<(), BoxError> {
    let (mut session, mut peer) = join(1, INITIAL_VITALS, &[]).await?;
    let responder = tokio::spawn(async move {
        assert_eq!(read_frame(&mut peer).await?, cast_intent(7));
        delta(&mut peer, 41, 20, 2, CAST_COOLDOWNS).await?;
        result(&mut peer, 42, 7, 1, &[8, 1]).await?;
        delta(&mut peer, 43, 3, 1, PAID_VITALS).await?;

        assert_eq!(read_frame(&mut peer).await?, cast_intent(8));
        result(&mut peer, 44, 8, 2, &[8, 10, 16, 6]).await?;
        assert_eq!(read_frame(&mut peer).await?, cast_intent(9));
        result(&mut peer, 45, 9, 2, &[8, 10, 16, 6]).await
    });

    let mut bar = ActionBar::default();
    let mut feedback = SpellFeedback::default();
    let spell = bar.spell(SPELL).ok_or("first action-bar slot")?;
    let accepted = cast_selected(&mut session, &mut feedback, spell, false).await?;
    assert_eq!(
        (accepted.command_id, accepted.status),
        (7, CommandStatus::Accepted)
    );
    assert_eq!(accepted.disposition, SpellCastDisposition::Cast);
    assert_eq!(feedback.text(), Some("Spell cast"));
    assert_eq!(
        accepted
            .actor_vitals_delta
            .ok_or("paid vitals")?
            .new_revision,
        2
    );
    assert_eq!(session.actor_vitals().ok_or("actor vitals")?.mana, 80);
    let events = session.take_events();
    let update = events
        .iter()
        .find_map(|event| match event {
            SessionEvent::ActorCooldowns(delta) => Some(&delta.value),
            _ => None,
        })
        .ok_or("cast cooldown delta")?;
    assert!(!update.snapshot);
    bar.apply_cooldowns(update);
    assert_eq!(bar.cooldown_at(false, 1, update.received_at), (1000, 1000));
    assert_eq!(bar.cooldown_at(true, 2, update.received_at), (1000, 1000));

    let refused = cast_selected(&mut session, &mut feedback, spell, false).await?;
    assert_eq!(
        (refused.command_id, refused.status),
        (8, CommandStatus::Rejected)
    );
    assert_eq!(refused.disposition, SpellCastDisposition::Rejected);
    assert!(refused.actor_vitals_delta.is_none());
    assert_eq!(
        feedback.text(),
        Some("This action is not permitted in a protection zone.")
    );
    assert_eq!(session.actor_vitals().ok_or("actor vitals")?.mana, 80);
    assert!(session.take_events().is_empty());
    let report = run_combat(&mut session, &mut feedback, CombatCommand::Cast(spell)).await?;
    assert_eq!(
        report.text(),
        Some("This action is not permitted in a protection zone.")
    );
    responder.await??;
    drop(session);

    let (reconnected, _peer) = join(2, PAID_VITALS, RECONNECT_COOLDOWNS).await?;
    let snapshot = reconnected
        .actor_cooldown_snapshot()
        .ok_or("reconnect cooldown snapshot")?;
    assert!(snapshot.snapshot);
    bar.apply_cooldowns(snapshot);
    assert_eq!(bar.cooldown_at(false, 1, snapshot.received_at), (750, 1000));
    assert_eq!(bar.cooldown_at(true, 2, snapshot.received_at), (750, 1000));
    assert_eq!(
        bar.remaining_ms_at(
            spell,
            &[2],
            snapshot.received_at + Duration::from_millis(749)
        ),
        1
    );
    assert_eq!(
        bar.remaining_ms_at(
            spell,
            &[2],
            snapshot.received_at + Duration::from_millis(750)
        ),
        0
    );
    Ok(())
}

fn cast_intent(command: u64) -> Vec<u8> {
    envelope(
        7,
        1,
        0,
        &message(&[
            scalar(1, command),
            scalar(2, 3),
            field(4, &[8, 1, 16, 1]),
            // The admitted GameSession id from `join`'s accepted field 1.
            field(16, &id(1)),
        ]),
    )
}

async fn result(
    peer: &mut DuplexStream,
    sequence: u64,
    command: u64,
    status: u64,
    payload: &[u8],
) -> Result<(), BoxError> {
    write_frame(
        peer,
        &envelope(
            8,
            1,
            sequence,
            &message(&[scalar(1, command), scalar(2, status), field(5, payload)]),
        ),
    )
    .await?;
    Ok(())
}

async fn delta(
    peer: &mut DuplexStream,
    sequence: u64,
    domain: u64,
    kind: u64,
    payload: &[u8],
) -> Result<(), BoxError> {
    write_frame(
        peer,
        &envelope(
            9,
            1,
            sequence,
            &message(&[
                scalar(1, domain),
                scalar(2, 1),
                scalar(3, 2),
                scalar(4, kind),
                field(5, payload),
            ]),
        ),
    )
    .await?;
    Ok(())
}

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

async fn join(
    generation: u64,
    vitals: &[u8],
    cooldowns: &[u8],
) -> Result<(Session<DuplexStream>, DuplexStream), BoxError> {
    let (client, mut peer) = tokio::io::duplex(65536);
    let accepted = message(&[
        field(1, &id(1)),
        field(2, &id(2)),
        field(3, &id(3)),
        scalar(4, generation),
        scalar(6, 7),
        scalar(7, 1),
        scalar(8, 1),
        scalar(9, 1),
        scalar(10, 6),
        scalar(10, 23),
        scalar(10, 618),
    ]);
    write_frame(&mut peer, &envelope(2, 0, 0, &accepted)).await?;
    let own = message(&[
        scalar(1, 1),
        field(2, &id(4)),
        scalar(3, 1),
        field(4, &[]),
        scalar(5, 1),
        scalar(6, 1),
        scalar(7, 100),
    ]);
    let spatial = message(&[
        field(1, &[1; 32]),
        field(2, &[]),
        field(3, &id(4)),
        field(4, &own),
    ]);
    let mut body = Vec::new();
    for (domain, kind, payload) in [
        (1, 2, spatial.as_slice()),
        (2, 1, &[]),
        (3, 1, vitals),
        (19, 1, &[]),
        (20, 1, cooldowns),
    ] {
        body.extend(field(
            1,
            &message(&[
                scalar(1, domain),
                scalar(2, 1),
                scalar(3, kind),
                field(4, payload),
            ]),
        ));
    }
    let begin = message(&[
        scalar(1, 1),
        scalar(2, 1),
        scalar(3, u64::try_from(body.len())?),
        scalar(4, 40),
    ]);
    for (kind, payload) in [
        (11, begin),
        (12, message(&[scalar(1, 1), field(3, &body)])),
        (13, scalar(1, 1)),
    ] {
        write_frame(&mut peer, &envelope(kind, generation, 0, &payload)).await?;
    }
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&id(4))?,
            admission_material: b"fixture-grant",
            client_build_id: "c04-replay",
            supported_capabilities: &[6, 23, 618],
            deadline: Duration::from_secs(1),
        },
    )
    .await?;
    read_frame(&mut peer).await?;
    Ok((session, peer))
}
