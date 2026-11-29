//! Bounded BGRA screenshot export and explicit automatic-capture policy.
#[path = "features/local-reference-preferences/capture_backlog.rs"]
mod backlog;
pub use backlog::CaptureBacklog;
use std::{
    io::{self, Write},
    path::Path,
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}
/// One rendered frame and its game-map rectangle, excluding other desktop applications.
#[derive(Clone, Copy)]
pub struct Frame<'a> {
    pub width: u32,
    pub height: u32,
    pub bgra: &'a [u8],
    pub game: Rect,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Manual,
    Level,
    Death,
    Achievement,
}
#[derive(Debug, Default)]
pub struct CapturePolicy {
    pub level: bool,
    pub death: bool,
    pub achievement: bool,
    last_sequence: Option<u64>,
}
impl CapturePolicy {
    /// Caller supplies the session's increasing event sequence, preventing repeated captures.
    pub fn capture(&mut self, event: Event, sequence: u64) -> bool {
        let enabled = match event {
            Event::Manual => true,
            Event::Level => self.level,
            Event::Death => self.death,
            Event::Achievement => self.achievement,
        };
        if !enabled || self.last_sequence.is_some_and(|last| sequence <= last) {
            return false;
        }
        self.last_sequence = Some(sequence);
        true
    }
}
/// Save either the entire supplied frame or a selected game-view rectangle as a top-down BMP.
/// Frame acquisition remains with the renderer; this function never captures other applications.
pub fn save_bmp(path: &Path, width: u32, height: u32, bgra: &[u8], crop: Rect) -> io::Result<()> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            tr!("Invalid screenshot dimensions, frame or crop"),
        )
    };
    let pixels = u64::from(width) * u64::from(height);
    if width == 0
        || height == 0
        || width > 16384
        || height > 16384
        || pixels > 32 * 1024 * 1024
        || u64::try_from(bgra.len()).map_err(|_| invalid())? != pixels * 4
        || crop.width == 0
        || crop.height == 0
        || crop.x.checked_add(crop.width).is_none_or(|end| end > width)
        || crop
            .y
            .checked_add(crop.height)
            .is_none_or(|end| end > height)
    {
        return Err(invalid());
    }
    let size = crop.width * crop.height * 4;
    let mut header = [0u8; 54];
    header[..2].copy_from_slice(b"BM");
    header[2..6].copy_from_slice(&(54 + size).to_le_bytes());
    header[10..14].copy_from_slice(&54u32.to_le_bytes());
    header[14..18].copy_from_slice(&40u32.to_le_bytes());
    header[18..22].copy_from_slice(&(crop.width as i32).to_le_bytes());
    header[22..26].copy_from_slice(&(-(crop.height as i32)).to_le_bytes());
    header[26..28].copy_from_slice(&1u16.to_le_bytes());
    header[28..30].copy_from_slice(&32u16.to_le_bytes());
    header[34..38].copy_from_slice(&size.to_le_bytes());
    let mut file = crate::play::screenshot::create_capture_file(path)?;
    file.write_all(&header)?;
    for y in crop.y..crop.y + crop.height {
        let offset = ((u64::from(y) * u64::from(width) + u64::from(crop.x)) * 4) as usize;
        file.write_all(&bgra[offset..offset + crop.width as usize * 4])?;
    }
    file.sync_all()
}

/// Server-owned observations sampled by the desktop shell. The first sample is a baseline.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct CombatCaptureFacts {
    pub record_resets: u64,
    pub damage_record: u32,
    pub healing_record: u32,
    pub reward_collections: u64,
}

const MAX_TRACKED_ATTACKERS: usize = 256;

type Attacker = Option<oteryn_session::EntityRef>;

#[derive(Debug)]
pub(crate) struct PvpCaptureReport {
    pub(crate) received_at: std::time::Instant,
    pub(crate) incoming: Vec<(u64, [u8; 16], u64)>,
    pub(crate) outgoing: Vec<u64>,
}

#[derive(Debug, Default)]
pub(crate) struct PlayerHits {
    open: std::collections::BTreeSet<Attacker>,
    pub(crate) pending: std::collections::VecDeque<(Attacker, std::time::Instant)>,
}

impl PlayerHits {
    pub(crate) fn close_engagements(&mut self) {
        self.open.clear();
    }

    fn observe(&mut self, attacker: Attacker) {
        if self.open.len() < MAX_TRACKED_ATTACKERS && self.open.insert(attacker) {
            if self.pending.len() == MAX_TRACKED_ATTACKERS {
                self.pending.pop_front();
            }
            self.pending
                .push_back((attacker, std::time::Instant::now()));
        }
    }
}

impl CombatCaptureFacts {
    pub(crate) fn reset_impact_records(&mut self) {
        self.record_resets = self.record_resets.saturating_add(1);
        self.damage_record = 0;
        self.healing_record = 0;
    }

    pub(crate) fn observe(
        &mut self,
        fact: &oteryn_session::analyser_transport::AnalyserFact,
        hits: &mut PlayerHits,
        attacker: Option<oteryn_session::EntityRef>,
    ) {
        use oteryn_session::analyser_transport::{
            AnalyserDamageSource, AnalyserFact, AnalyserImpact,
        };
        if let AnalyserFact::Impact(impact) = fact {
            match impact {
                AnalyserImpact::Damage { value, .. } => {
                    self.damage_record = self.damage_record.max(value.get())
                }
                AnalyserImpact::Healing(value) => {
                    self.healing_record = self.healing_record.max(value.get())
                }
            }
        } else if matches!(
            fact,
            AnalyserFact::DamageInput {
                source: AnalyserDamageSource::Player,
                ..
            }
        ) {
            hits.observe(attacker);
        }
    }
}
#[derive(Debug, Clone, Copy, Default)]
pub struct Facts {
    pub level: Option<u32>,
    pub deaths: u64,
    pub achievement: Option<u32>,
}
#[derive(Debug, Default)]
pub struct CaptureController {
    pub policy: CapturePolicy,
    previous: Option<Facts>,
    pending: bool,
}
impl CaptureController {
    pub fn cancel(&mut self) {
        self.pending = false;
    }
    pub fn manual(&mut self) {
        self.pending = true;
    }
    pub fn pending(&self) -> bool {
        self.pending
    }
    pub fn observe(&mut self, facts: Facts) {
        if let Some(old) = self.previous {
            self.pending |=
                self.policy.level && old.level.zip(facts.level).is_some_and(|(a, b)| b > a);
            self.pending |= self.policy.death && facts.deaths > old.deaths;
            self.pending |= self.policy.achievement
                && old
                    .achievement
                    .zip(facts.achievement)
                    .is_some_and(|(a, b)| b > a);
        }
        self.previous = Some(facts);
    }
    pub fn save(
        &mut self,
        path: &Path,
        width: u32,
        height: u32,
        bgra: &[u8],
        crop: Rect,
    ) -> io::Result<()> {
        save_bmp(path, width, height, bgra, crop)?;
        self.pending = false;
        Ok(())
    }
    pub fn reset_session(&mut self) {
        self.previous = None;
        self.pending = false;
    }
}
