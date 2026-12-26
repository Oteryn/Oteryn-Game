//! Fixed source text captured after current source/fence admission; no arbitrary text API.
use crate::creature_auto_attack::AttackError;
use oteryn_protocol_oteryn::chat::{ChatLine, ChatSpeaker, ChatSpeechMode};
use oteryn_protocol_oteryn::world_spatial::ActorPosition;
use std::num::NonZeroU64;
use {
    oteryn_gameplay_entities::{ChannelRuntimeV1, MovementLocalPosition},
    oteryn_gameplay_foundation::foundation::ExactActorRef,
};
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Lines<'a> {
    gaz_healed: &'a str,
    gaz_healing: &'a str,
    omrafir_inhale: &'a str,
    omrafir_exhale: &'a str,
    omrafir_boom: &'a str,
    omrafir_heal: &'a str,
    gaz_channel: &'a str,
    gaz_cast: &'a str,
    tenebris_channel: &'a str,
    gaz_minions: &'a str,
    generator_explosion: &'a str,
    fiend_revived: &'a str,
    generator_warning: &'a str,
    lisa_healed: &'a str,
    lisa_healing: &'a str,
}

#[allow(
    clippy::expect_used,
    reason = "invalid embedded text is a build defect"
)]
static LINES: std::sync::LazyLock<Lines<'static>> = std::sync::LazyLock::new(|| {
    let source = include_str!("../../../../../../content/encounters/bosses/callback-speech.json");
    assert!(source.trim_start().starts_with('{'));
    serde_json::from_str(source).expect("invalid callback-speech text")
});

#[test]
fn embedded_callback_speech_loads() {
    std::sync::LazyLock::force(&LINES);
}

#[derive(Debug, Clone, Copy)]
pub enum OmrafirSpeech {
    Inhale,
    Exhale,
    Boom,
    Heal,
}
pub struct CallbackSpeech {
    actor: ExactActorRef,
    at: MovementLocalPosition,
    line: ChatLine,
}
impl CallbackSpeech {
    fn capture(
        r: &ChannelRuntimeV1,
        actor: ExactActorRef,
        key: &str,
        name: &str,
        text: &str,
        mode: ChatSpeechMode,
    ) -> Result<Self, AttackError> {
        if !r.matches_live_creature_identity(actor, key.as_bytes()) {
            return Err(AttackError::StaleIssuer);
        }
        let at = r
            .read_actor_position(actor)
            .map_err(|_| AttackError::StaleIssuer)?
            .position();
        Ok(Self {
            actor,
            at,
            line: ChatLine::Local {
                speaker: ChatSpeaker {
                    identity: actor.placement_identity(),
                    generation: NonZeroU64::new(actor.actor_local_generation())
                        .ok_or(AttackError::StaleIssuer)?,
                },
                speaker_name: name.into(),
                mode,
                text: text.into(),
                position: ActorPosition {
                    x: at.x,
                    y: at.y,
                    floor: at.floor,
                },
            },
        })
    }
    pub fn gaz_heal(
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        completion: bool,
    ) -> Result<Self, AttackError> {
        Self::capture(
            runtime,
            actor,
            "oteryn:creature.gaz_haragoth",
            "Gaz'haragoth",
            if completion {
                LINES.gaz_healed
            } else {
                LINES.gaz_healing
            },
            ChatSpeechMode::Yell,
        )
    }
    pub fn omrafir(
        r: &ChannelRuntimeV1,
        actor: ExactActorRef,
        kind: OmrafirSpeech,
    ) -> Result<Self, AttackError> {
        let (text, mode) = match kind {
            OmrafirSpeech::Inhale => (LINES.omrafir_inhale, ChatSpeechMode::Yell),
            OmrafirSpeech::Exhale => (LINES.omrafir_exhale, ChatSpeechMode::Yell),
            OmrafirSpeech::Boom => (LINES.omrafir_boom, ChatSpeechMode::Yell),
            OmrafirSpeech::Heal => (LINES.omrafir_heal, ChatSpeechMode::Say),
        };
        Self::capture(r, actor, "oteryn:creature.omrafir", "Omrafir", text, mode)
    }
    pub fn cast(
        r: &ChannelRuntimeV1,
        actor: ExactActorRef,
        key: &str,
        completion: bool,
    ) -> Result<Option<Self>, AttackError> {
        let (name, text) = match (key, completion) {
            ("oteryn:creature.gaz_haragoth", false) => ("Gaz'haragoth", LINES.gaz_channel),
            ("oteryn:creature.gaz_haragoth", true) => ("Gaz'haragoth", LINES.gaz_cast),
            ("oteryn:creature.lady_tenebris", false) => ("Lady Tenebris", LINES.tenebris_channel),
            _ => return Ok(None),
        };
        Self::capture(r, actor, key, name, text, ChatSpeechMode::Yell).map(Some)
    }
    // Only the spawn owner calls this after source-qualified physical admissions.
    pub fn spawn(
        r: &ChannelRuntimeV1,
        actor: ExactActorRef,
        key: &str,
    ) -> Result<Option<Self>, AttackError> {
        let (name, text, mode) = match key {
            "oteryn:creature.gaz_haragoth" => {
                ("Gaz'haragoth", LINES.gaz_minions, ChatSpeechMode::Say)
            }
            "oteryn:creature.glooth_generator" => (
                "Glooth Generator",
                LINES.generator_explosion,
                ChatSpeechMode::Yell,
            ),
            "oteryn:creature.shadow_fiend" => {
                ("Shadow Fiend", LINES.fiend_revived, ChatSpeechMode::Say)
            }
            _ => return Ok(None),
        };
        Self::capture(r, actor, key, name, text, mode).map(Some)
    }
    pub fn generator_warning(
        r: &ChannelRuntimeV1,
        actor: ExactActorRef,
    ) -> Result<Self, AttackError> {
        Self::capture(
            r,
            actor,
            "oteryn:creature.glooth_generator",
            "Glooth Generator",
            LINES.generator_warning,
            ChatSpeechMode::Yell,
        )
    }
    /// The exact source incarnation captured before a callback may retire it.
    /// lisa_heal.lua:11,15 exact source lines, after the heal owner commits.
    pub fn threshold_heal(
        r: &ChannelRuntimeV1,
        actor: ExactActorRef,
        key: &str,
        completion: bool,
    ) -> Result<Option<Self>, AttackError> {
        if key != "oteryn:creature.lisa" {
            return Ok(None);
        }
        Self::capture(
            r,
            actor,
            key,
            "Lisa",
            if completion {
                LINES.lisa_healed
            } else {
                LINES.lisa_healing
            },
            ChatSpeechMode::MonsterSay,
        )
        .map(Some)
    }
    pub fn actor(&self) -> ExactActorRef {
        self.actor
    }
    pub fn position(&self) -> MovementLocalPosition {
        self.at
    }
    pub fn line(&self) -> &ChatLine {
        &self.line
    }
}
