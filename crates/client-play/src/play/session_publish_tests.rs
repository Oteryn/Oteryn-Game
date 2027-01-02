//! An idle pass of the session task leaves what it handed over before alone.
use super::*;
use crate::play::{mailbox::lock, play_channel};
use oteryn_client_runtime::cyclopedia_tracker::{
    TrackerEntry, TrackerSnapshot, encode_domain_snapshot,
};
use oteryn_session::{ActorPosition, ChatLine, ChatRoomSet, EntityDetail, EntityKind, EntityRef};

#[derive(Default)]
struct Peer {
    tracker: Vec<u8>,
    entities: Vec<WorldSpatialEntity>,
    revision: u64,
    lines: Vec<ChatLine>,
}

impl Stepper for Peer {
    fn feature_snapshot(&self, domain: u32) -> Option<Vec<u8>> {
        (domain == 98).then(|| self.tracker.clone())
    }
    fn entities_changed(&self, held: &[WorldSpatialEntity]) -> Option<Vec<WorldSpatialEntity>> {
        (held != self.entities).then(|| self.entities.clone())
    }
    fn battle_floor(&self) -> Option<i16> {
        Some(7)
    }
    fn chat_stamp(&self) -> Option<(u64, usize)> {
        Some((self.revision, self.lines.len()))
    }
    fn chat_state(&self) -> Option<(ChatRoomSet, Vec<ChatLine>)> {
        Some((ChatRoomSet::default(), self.lines.clone()))
    }
    async fn serve(&mut self, _: Duration) -> Result<(), SessionError> {
        Ok(())
    }
    fn drain(&mut self) -> Vec<SessionEvent> {
        Vec::new()
    }
    async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }
    async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }
    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Ok(None)
    }
}

fn tracker(kill_count: u32) -> Option<Vec<u8>> {
    let snapshot = |boss| TrackerSnapshot {
        boss,
        entries: vec![TrackerEntry {
            creature_key: "oteryn:creature.rat".into(),
            kill_count,
            thresholds: [5, 25, 250],
            completed: false,
        }],
    };
    encode_domain_snapshot(&snapshot(false), &snapshot(true))
}

fn creature(health_percent: u8) -> WorldSpatialEntity {
    WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: EntityKind::Creature,
        entity: EntityRef {
            identity: [1; 16],
            generation: 1,
        },
        position: ActorPosition {
            x: 100,
            y: 200,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent,
        },
    }
}

#[test]
fn an_idle_pass_publishes_only_what_changed() -> Result<(), Box<dyn std::error::Error>> {
    let (link, _commands, outbox) = play_channel();
    let mut held = Vec::new();
    let mut peer = Peer {
        tracker: tracker(1).ok_or("tracker")?,
        entities: vec![creature(100)],
        revision: 1,
        lines: vec![ChatLine::Dropped],
    };
    let seen = || {
        let mailbox = lock(&link.mailbox);
        (
            mailbox.cyclopedia_tracker.bestiary_snapshot.is_some(),
            mailbox.battle.rows.len(),
            mailbox.chat.lines.len(),
        )
    };
    publish(&mut peer, &outbox, &mut held);
    assert_eq!(seen(), (true, 1, 1));

    // Taken away here, so that a second publication would show.
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.cyclopedia_tracker.bestiary_snapshot = None;
        mailbox.battle.rows.clear();
        mailbox.chat.lines.clear();
    }
    publish(&mut peer, &outbox, &mut held);
    assert_eq!(seen(), (false, 0, 0));

    peer.tracker = tracker(2).ok_or("tracker")?;
    peer.entities = vec![creature(50)];
    peer.revision = 2;
    publish(&mut peer, &outbox, &mut held);
    assert_eq!(seen(), (true, 1, 1));
    Ok(())
}

/// A new session starts from nothing, also when it holds the same as the one before.
#[test]
fn a_new_session_publishes_an_equal_chat_log_again() {
    let (link, _commands, outbox) = play_channel();
    let mut peer = Peer {
        revision: 1,
        lines: vec![ChatLine::Dropped],
        ..Peer::default()
    };
    outbox.chat_publish(&peer);
    lock(&link.mailbox).chat.lines.clear();
    outbox.chat_extras_reset();
    outbox.chat_publish(&peer);
    assert_eq!(lock(&link.mailbox).chat.lines.len(), 1);
    // A line cleared from the log changes no revision.
    peer.lines.clear();
    outbox.chat_publish(&peer);
    assert!(lock(&link.mailbox).chat.lines.is_empty());
}
