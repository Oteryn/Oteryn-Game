//! Core part of `gameplay_transport::tibiadrome`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod modifiers;

#[cfg(any(test, feature = "test-support"))]
use crate::durability::tibiadrome as rules;
#[cfg(any(test, feature = "test-support"))]
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::CommandRef;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::MovementLocalPosition;
use oteryn_protocol_oteryn::arena as wire;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
#[cfg(any(test, feature = "test-support"))]
use std::time::Duration;
use std::time::Instant;

#[derive(Default)]
pub struct Drome {
    /// Mechanics-only tests exercise the preexisting physical path without donor qualification.
    #[cfg(any(test, feature = "test-support"))]
    pub mechanics_test_context: std::sync::atomic::AtomicBool,
    #[cfg(any(test, feature = "test-support"))]
    pub mechanics_test_hazards: std::sync::atomic::AtomicBool,
    #[cfg(any(test, feature = "test-support"))]
    pub mechanics_test_native_pool: std::sync::atomic::AtomicBool,
    pub command: tokio::sync::Mutex<()>,
    pub live: Mutex<HashMap<GameSessionId, Live>>,
    /// Entries whose durable acceptance or physical installation is not finished yet.
    pub pending: Mutex<HashMap<GameSessionId, PendingEntry>>,
}

#[cfg(any(test, feature = "test-support"))]
impl Drome {
    pub fn test_exploding_corpses(
        &self,
        runtime: &mut ChannelRuntimeV1,
        session: GameSessionId,
    ) -> Result<(), &'static str> {
        modifiers::select_test_modifier(self, runtime, session,
            oteryn_gameplay_entities::runtime_actor_carrier::tibiadrome_modifiers::DromeModifier::ExplodingCorpses)
    }
    pub fn test_somersault(
        &self,
        runtime: &mut ChannelRuntimeV1,
        session: GameSessionId,
    ) -> Result<(), &'static str> {
        modifiers::select_test_modifier(self, runtime, session,
            oteryn_gameplay_entities::runtime_actor_carrier::tibiadrome_modifiers::DromeModifier::Somersault)
    }
    /// Another participant's preparing battle gathered at `center`, as its own Enter leaves it.
    pub fn test_seed_preparing_battle(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
        center: MovementLocalPosition,
        rotation: u32,
    ) -> Result<(), &'static str> {
        let battle = Battle {
            modifiers: None,
            rotation,
            modifier_deaths: Vec::new(),
            center,
            opponents: Vec::new(),
            wave: 0,
            completed: 0,
            clears: 0,
            preparing: true,
            deadline: Instant::now() + Duration::from_secs(u64::from(rules::PREPARATION_SECONDS)),
            wave_deadline_ms: 0,
            ended: false,
        };
        self.live.lock().map_err(|_| "Drome live owner")?.insert(
            session,
            Live {
                actor,
                run: [0x5e; 16],
                origin: center,
                battle: Arc::new(Mutex::new(battle)),
                ended: false,
                persisted: 0,
                health: 0,
                mana: 0,
            },
        );
        Ok(())
    }
    pub fn test_is_live(&self, session: GameSessionId) -> bool {
        self.live
            .lock()
            .is_ok_and(|live| live.get(&session).is_some_and(|current| !current.ended))
    }
}

pub struct Live {
    pub actor: ExactActorRef,
    pub run: [u8; 16],
    pub origin: MovementLocalPosition,
    pub battle: Arc<Mutex<Battle>>,
    pub ended: bool,
    pub persisted: u32,
    pub health: u32,
    pub mana: u32,
}

/// A staged participant, kept until the durable record and the runtime agree.
pub struct PendingEntry {
    pub live: Live,
    pub wave: u32,
    pub staged: Instant,
    /// The Enter and its payload, to read whether it was stored.
    pub command: CommandRef,
    pub payload: Vec<u8>,
}

pub struct Battle {
    pub modifiers: Option<modifiers::ModifierOwner>,
    pub rotation: u32,
    pub modifier_deaths: Vec<ExactActorRef>,
    pub center: MovementLocalPosition,
    pub opponents: Vec<ExactActorRef>,
    pub wave: u32,
    pub completed: u32,
    pub clears: u32,
    pub preparing: bool,
    pub deadline: Instant,
    pub wave_deadline_ms: u64,
    pub ended: bool,
}
