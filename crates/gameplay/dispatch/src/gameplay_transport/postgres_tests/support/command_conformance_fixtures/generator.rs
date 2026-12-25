//! C4 command conformance: a seeded step generator over every registered command id.
//!
//! The wire payloads are protobuf-shaped (tag varint, varint or length-delimited fields). A
//! command without a typed generator gets the schemaless generator, which builds messages of
//! that shape from value pools: boundary integers (0, 1, limit, limit+1, `u64::MAX`), the
//! other player's identifiers and entity reference, and the acting player's own. Typed
//! generators encode with the protocol crate's own encoders, so a decoder accepts them.
//!
//! The generator is a SplitMix64 stream from a fixed seed, so a CI run is reproducible; the
//! shrinker removes steps from a failing sequence while the failure still reproduces.

use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

/// Every command id the router dispatches: the dispatch value-command inventory, which
/// `value_command_guard` keeps equal to the mechanic manifests plus the handwritten routes.
pub(in super::super) fn registered_command_ids() -> Result<Vec<u32>, String> {
    let mut ids = std::collections::BTreeSet::new();
    for line in include_str!("../../../../../tests/value_commands.tsv")
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
    {
        let id = line
            .split('\t')
            .nth(1)
            .ok_or_else(|| format!("inventory row without a command id: {line}"))?;
        ids.insert(
            id.parse::<u32>()
                .map_err(|error| format!("{line}: {error}"))?,
        );
    }
    Ok(ids.into_iter().collect())
}

/// How a step's payload is built for one command id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum Gen {
    /// Protobuf-shaped messages from the shared value pools.
    Schemaless,
    /// `USE` of an item handle (command 2).
    UseItem,
    /// `ITEM_MOVE` into the main backpack or a named container (command 9).
    ItemMove,
    /// Attack target: the other player, the actor itself, a stale generation or none (11).
    AttackTarget,
    /// Player trade: offer to the other player, accept, cancel, look (78).
    PlayerTrade,
    /// Task board: query, select, claim, talisman upgrade, with out-of-range tasks (89).
    TaskBoard,
}

/// One row per registered command id. A new command id fails
/// `command_conformance_every_registered_command_has_a_generator` until it gets a row here.
pub(in super::super) const GENERATORS: &[(u32, Gen)] = &{
    const IDS: [u32; 241] = [
        1, 2, 3, 7, 8, 9, 10, 11, 12, 13, 14, 15, 21, 22, 23, 25, 30, 31, 32, 33, 36, 38, 40, 41, 45,
        46, 48, 49, 50, 56, 57, 60, 61, 64, 66, 67, 68, 69, 72, 73, 76, 77, 78, 79, 80, 81, 84, 85,
        89, 93, 97, 98, 102, 103, 109, 113, 114, 115, 119, 124, 133, 153, 155, 160, 161, 168, 169,
        170, 171, 172, 173, 174, 175, 176, 177, 178, 179, 180, 181, 182, 183, 184, 185, 186, 220,
        232, 240, 308, 309, 340, 348, 354, 355, 378, 379, 380, 383, 384, 387, 388, 390, 391, 392,
        393, 394, 395, 402, 424, 428, 429, 430, 431, 436, 440, 444, 445, 446, 447, 470, 484, 488,
        491, 492, 493, 494, 495, 496, 501, 502, 503, 504, 505, 560, 561, 640, 641, 660, 662, 664,
        668, 669, 730, 731, 732, 733, 734, 735, 736, 737, 738, 739, 740, 741, 6116, 6117, 6118,
        6119, 6120, 6121, 6124, 6125, 6126, 6127, 6128, 6129, 6144, 6145, 6147, 6172, 6174, 6178,
        6187, 6188, 6196, 6210, 6211, 6212, 6213, 6214, 6240, 6241, 6242, 6243, 6244, 6245, 6246,
        6247, 6248, 6251, 6252, 6253, 6318, 6319, 6321, 6322, 6323, 6324, 6325, 6327, 6328, 6329,
        6330, 6331, 6333, 6334, 6335, 6336, 6337, 6345, 6352, 6354, 6355, 6356, 6357, 6358, 6359,
        6360, 6363, 6364, 6365, 6369, 6370, 6371, 6372, 6375, 6376, 6377, 6378, 6379, 6380, 6387,
        6388, 6389, 6390, 6391, 6411, 6466, 6467, 6475, 6476, 6478,
    ];
    let mut rows = [(0, Gen::Schemaless); IDS.len()];
    let mut index = 0;
    while index < IDS.len() {
        rows[index] = (
            IDS[index],
            match IDS[index] {
                2 => Gen::UseItem,
                9 => Gen::ItemMove,
                11 => Gen::AttackTarget,
                78 => Gen::PlayerTrade,
                89 => Gen::TaskBoard,
                _ => Gen::Schemaless,
            },
        );
        index += 1;
    }
    rows
};

/// The class of input a step carries; the invariants depend on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in super::super) enum InputClass {
    /// Encoded by a typed generator from in-range values.
    Valid,
    /// A typed generator at a boundary: 0, 1, limit, limit+1 or `u64::MAX`.
    Boundary,
    /// Names the other player's entity or identifiers.
    OtherPlayer,
    /// Protobuf-shaped bytes the command may not decode; a protocol close is allowed.
    Schemaless,
    /// Resends an earlier step's command id and payload.
    Replay,
    /// A frame of the previous connection generation: a protocol violation.
    StaleGeneration,
}

impl InputClass {
    pub(in super::super) const fn name(self) -> &'static str {
        match self {
            Self::Valid => "valid",
            Self::Boundary => "boundary",
            Self::OtherPlayer => "other_player",
            Self::Schemaless => "schemaless",
            Self::Replay => "replay",
            Self::StaleGeneration => "stale_generation",
        }
    }

    pub(in super::super) fn parse(name: &str) -> Option<Self> {
        [
            Self::Valid,
            Self::Boundary,
            Self::OtherPlayer,
            Self::Schemaless,
            Self::Replay,
            Self::StaleGeneration,
        ]
        .into_iter()
        .find(|class| class.name() == name)
    }

    /// A close is the conforming answer to these inputs.
    pub(in super::super) const fn is_protocol_violation(self) -> bool {
        matches!(self, Self::StaleGeneration)
    }
}

/// One generated command. `Replay` names the step index it resends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in super::super) struct Step {
    pub(in super::super) command: u32,
    pub(in super::super) class: InputClass,
    pub(in super::super) payload: Vec<u8>,
    pub(in super::super) replay_of: Option<usize>,
}

impl Step {
    /// `command:class:hex` (replays as `replay@index`), the allowlist reproduction format.
    pub(in super::super) fn encode(&self) -> String {
        match self.replay_of {
            Some(index) => format!("replay@{index}"),
            None => format!(
                "{}:{}:{}",
                self.command,
                self.class.name(),
                self.payload
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>()
            ),
        }
    }

    pub(in super::super) fn decode(text: &str, earlier: &[Step]) -> Result<Self, String> {
        if let Some(index) = text.strip_prefix("replay@") {
            let index: usize = index.parse().map_err(|_| format!("bad replay {text}"))?;
            let original = earlier
                .get(index)
                .ok_or_else(|| format!("replay of a later step {text}"))?;
            return Ok(Self {
                class: InputClass::Replay,
                replay_of: Some(index),
                ..original.clone()
            });
        }
        let mut parts = text.splitn(3, ':');
        let command = parts
            .next()
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| format!("bad step {text}"))?;
        let class = parts
            .next()
            .and_then(InputClass::parse)
            .ok_or_else(|| format!("bad class in {text}"))?;
        let hex = parts
            .next()
            .ok_or_else(|| format!("bad payload in {text}"))?;
        if hex.len() % 2 != 0 {
            return Err(format!("odd payload in {text}"));
        }
        let payload = (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| format!("bad hex in {text}"))?;
        Ok(Self {
            command,
            class,
            payload,
            replay_of: None,
        })
    }
}

/// SplitMix64: small, seedable and stable across platforms.
#[derive(Debug, Clone)]
pub(in super::super) struct Rng(u64);

impl Rng {
    pub(in super::super) const fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub(in super::super) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in `0..bound`; `bound` is never zero here.
    pub(in super::super) fn below(&mut self, bound: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(bound.max(1)).unwrap_or(1)).unwrap_or(0)
    }

    pub(in super::super) fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }

    fn pick<'a, T>(&mut self, values: &'a [T]) -> &'a T {
        &values[self.below(values.len())]
    }
}

/// What a generated payload may name.
#[derive(Debug, Clone)]
pub(in super::super) struct World {
    pub(in super::super) own: EntityRef,
    pub(in super::super) other: EntityRef,
    /// Ids the other player owns: character, account, item instances.
    pub(in super::super) other_ids: Vec<[u8; 16]>,
    /// Ids the acting player owns.
    pub(in super::super) own_ids: Vec<[u8; 16]>,
}

/// 0, 1, common protocol limits and their successors, and the integer maximum.
const BOUNDARIES: [u64; 12] = [
    0,
    1,
    2,
    100,
    101,
    255,
    256,
    65_535,
    65_536,
    0xffff_ffff,
    0x1_0000_0000,
    u64::MAX,
];

pub(in super::super) fn push_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push(u8::try_from(value & 0x7f).unwrap_or(0) | 0x80);
        value >>= 7;
    }
    out.push(u8::try_from(value).unwrap_or(0));
}

fn push_varint_field(out: &mut Vec<u8>, field: u64, value: u64) {
    push_varint(out, field << 3);
    push_varint(out, value);
}

fn push_bytes_field(out: &mut Vec<u8>, field: u64, bytes: &[u8]) {
    push_varint(out, (field << 3) | 2);
    push_varint(out, u64::try_from(bytes.len()).unwrap_or(u64::MAX));
    out.extend_from_slice(bytes);
}

fn entity(reference: &EntityRef) -> Vec<u8> {
    let mut out = Vec::new();
    push_bytes_field(&mut out, 1, &reference.identity);
    push_varint_field(&mut out, 2, reference.generation);
    out
}

/// A protobuf-shaped message of at most `depth` nested levels.
fn schemaless_message(rng: &mut Rng, world: &World, depth: u32) -> (Vec<u8>, bool) {
    let mut out = Vec::new();
    let mut names_other = false;
    for _ in 0..=rng.below(3) {
        let field = 1 + u64::try_from(rng.below(8)).unwrap_or(0);
        match rng.below(8) {
            0..=2 => push_varint_field(&mut out, field, *rng.pick(&BOUNDARIES)),
            3 => push_varint_field(&mut out, field, rng.next() % 64),
            4 => {
                names_other = true;
                push_bytes_field(&mut out, field, &entity(&world.other));
            }
            5 => {
                let (ids, other) = if rng.chance(70) {
                    (&world.other_ids, true)
                } else {
                    (&world.own_ids, false)
                };
                if let Some(id) = ids.get(rng.below(ids.len())) {
                    names_other |= other;
                    push_bytes_field(&mut out, field, id);
                }
            }
            6 if depth > 0 => {
                let (inner, other) = schemaless_message(rng, world, depth - 1);
                names_other |= other;
                push_bytes_field(&mut out, field, &inner);
            }
            _ => {
                let length = rng.below(24);
                let bytes: Vec<u8> = (0..length)
                    .map(|_| u8::try_from(rng.next() & 0xff).unwrap_or(0))
                    .collect();
                push_bytes_field(&mut out, field, &bytes);
            }
        }
    }
    (out, names_other)
}

fn typed(rng: &mut Rng, world: &World, generator: Gen) -> (Vec<u8>, InputClass) {
    use oteryn_protocol_oteryn::player_trade::{Intent, encode_intent};
    let boundary = rng.chance(35);
    let class = if boundary {
        InputClass::Boundary
    } else {
        InputClass::Valid
    };
    let handle = if boundary {
        *rng.pick(&BOUNDARIES)
    } else {
        1 + rng.next() % 12
    };
    match generator {
        Gen::Schemaless => (Vec::new(), InputClass::Schemaless),
        Gen::UseItem => {
            use oteryn_protocol_oteryn::world_object::encode_use_item_intent;
            match std::num::NonZeroU64::new(handle) {
                Some(handle) => (encode_use_item_intent(handle), class),
                None => {
                    // A zero handle, which the encoder cannot express.
                    let mut inner = Vec::new();
                    push_varint_field(&mut inner, 1, 0);
                    let mut out = Vec::new();
                    push_bytes_field(&mut out, 2, &inner);
                    (out, InputClass::Boundary)
                }
            }
        }
        Gen::ItemMove => {
            use oteryn_protocol_oteryn::item_view::{
                ItemMoveDestination, ItemMoveIntent, encode_item_move_intent,
            };
            let source = std::num::NonZeroU64::new(handle).unwrap_or(std::num::NonZeroU64::MIN);
            let destination = if rng.chance(50) {
                ItemMoveDestination::MainBackpack
            } else {
                let container = std::num::NonZeroU64::new(1 + rng.next() % 12)
                    .unwrap_or(std::num::NonZeroU64::MIN);
                ItemMoveDestination::Container(container, None)
            };
            (
                encode_item_move_intent(&ItemMoveIntent {
                    source,
                    destination,
                })
                .unwrap_or_default(),
                class,
            )
        }
        Gen::AttackTarget => {
            let target = match rng.below(4) {
                0 => None,
                1 => Some(world.own),
                2 => Some(EntityRef {
                    generation: world.other.generation.wrapping_add(1).max(1),
                    ..world.other
                }),
                _ => Some(world.other),
            };
            let mut out = Vec::new();
            if let Some(target) = &target {
                push_bytes_field(&mut out, 1, &entity(target));
            }
            let class = if target.is_some_and(|t| t.identity == world.other.identity) {
                InputClass::OtherPlayer
            } else {
                InputClass::Valid
            };
            (out, class)
        }
        Gen::PlayerTrade => {
            let trade_id = world.other_ids.first().copied().unwrap_or([0x5a; 16]);
            let intent = match rng.below(4) {
                0 => Intent::Offer {
                    partner: world.other,
                    item: handle.max(1),
                },
                1 => Intent::Accept { trade_id },
                2 => Intent::Cancel,
                _ => Intent::Look {
                    trade_id,
                    counter_offer: rng.chance(50),
                },
            };
            let class = if matches!(intent, Intent::Offer { .. }) {
                class
            } else {
                InputClass::OtherPlayer
            };
            (encode_intent(intent).unwrap_or_default(), class)
        }
        Gen::TaskBoard => {
            let (action, task) = if boundary {
                (rng.next() % 5, *rng.pick(&[0, 1, 5, 6, 255, u64::MAX]))
            } else {
                let action = rng.next() % 4;
                (action, if action == 0 { 0 } else { 1 + rng.next() % 4 })
            };
            let mut out = Vec::new();
            push_varint_field(&mut out, 1, action);
            push_varint_field(&mut out, 2, task);
            (out, class)
        }
    }
}

/// `steps` generated steps; replays point backwards, and the stale-generation frame, which
/// closes the connection, is only ever the last step.
pub(in super::super) fn sequence(
    rng: &mut Rng,
    world: &World,
    steps: usize,
    selectable: impl Fn(u32) -> bool,
) -> Vec<Step> {
    // A client sends only commands of capabilities it selected; the rest are not inputs.
    let generators: Vec<(u32, Gen)> = GENERATORS
        .iter()
        .copied()
        .filter(|(command, _)| selectable(*command))
        .collect();
    let mut out: Vec<Step> = Vec::with_capacity(steps);
    if generators.is_empty() {
        return out;
    }
    while out.len() < steps {
        let last = out.len() + 1 == steps;
        if !out.is_empty() && rng.chance(12) {
            let index = rng.below(out.len());
            if out[index].replay_of.is_none() && out[index].class != InputClass::StaleGeneration {
                out.push(Step {
                    class: InputClass::Replay,
                    replay_of: Some(index),
                    ..out[index].clone()
                });
                continue;
            }
        }
        let &(command, generator) = rng.pick(&generators);
        let (payload, class) = if generator == Gen::Schemaless || rng.chance(20) {
            let (payload, other) = schemaless_message(rng, world, 2);
            (
                payload,
                if other {
                    InputClass::OtherPlayer
                } else {
                    InputClass::Schemaless
                },
            )
        } else {
            typed(rng, world, generator)
        };
        let class = if last && rng.chance(50) {
            InputClass::StaleGeneration
        } else {
            class
        };
        out.push(Step {
            command,
            class,
            payload,
            replay_of: None,
        });
    }
    out
}

/// Remove steps while `reproduces` holds, chunk by chunk then one by one (ddmin), within
/// `attempts` re-runs. Replays of a removed step are removed with it.
pub(in super::super) async fn shrink(
    mut failing: Vec<Step>,
    mut attempts: usize,
    mut reproduces: impl AsyncFnMut(&[Step]) -> bool,
) -> Vec<Step> {
    let mut chunk = failing.len().div_ceil(2).max(1);
    while chunk >= 1 && attempts > 0 {
        let mut at = 0;
        let mut removed_any = false;
        while at < failing.len() && attempts > 0 {
            let candidate = without(&failing, at, chunk);
            attempts -= 1;
            if !candidate.is_empty() && reproduces(&candidate).await {
                failing = candidate;
                removed_any = true;
            } else {
                at += chunk;
            }
        }
        if chunk == 1 && !removed_any {
            break;
        }
        chunk = (chunk / 2).max(1);
    }
    failing
}

/// The sequence without `chunk` steps from `at`, renumbering the replays that remain.
pub(in super::super) fn without(steps: &[Step], at: usize, chunk: usize) -> Vec<Step> {
    let removed = at..(at + chunk).min(steps.len());
    let mut map = vec![None; steps.len()];
    let mut out: Vec<Step> = Vec::new();
    for (index, step) in steps.iter().enumerate() {
        if removed.contains(&index) {
            continue;
        }
        let mut step = step.clone();
        if let Some(original) = step.replay_of {
            match map[original] {
                Some(renumbered) => step.replay_of = Some(renumbered),
                None => continue,
            }
        }
        map[index] = Some(out.len());
        out.push(step);
    }
    out
}
