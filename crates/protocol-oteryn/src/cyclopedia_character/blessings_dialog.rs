//! Self-only blessing details, selected through capability 503 and command 388.
use super::protection::Forecast;

pub const CAPABILITY_BLESSINGS_DIALOG_V1: u32 = 503;
pub const SELECTOR: u8 = 134;
pub const MAX_HISTORY: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    pub at_unix_ms: u64,
    pub acquired: bool,
    pub blessings: Vec<String>,
    /// Durable NPC identity or death spatial position for this event, when recorded.
    pub location: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub forecast: Forecast,
    pub blessings: Vec<String>,
    /// Reduction from the normal, unblessed experience penalty, before XP capping.
    pub experience_protection_percent: u8,
    /// The accepted death writer preserves all skill and magic progress.
    pub skill_protection_percent: u8,
    /// Newest twenty recorded acquisitions/consumptions, ordered by Character revision.
    pub history: Vec<HistoryEntry>,
}

fn keys(out: &mut Vec<u8>, values: &[String]) -> Option<()> {
    if values.len() > 8 {
        return None;
    }
    out.push(values.len() as u8);
    let mut previous = "";
    for key in values {
        if key.is_empty()
            || key.len() > 128
            || key.as_str() <= previous
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
        {
            return None;
        }
        previous = key;
        out.push(key.len() as u8);
        out.extend_from_slice(key.as_bytes());
    }
    Some(())
}
fn take<'a>(tail: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (value, rest) = tail.split_at_checked(n)?;
    *tail = rest;
    Some(value)
}
fn read_keys(tail: &mut &[u8]) -> Option<Vec<String>> {
    let count = take(tail, 1)?[0];
    if count > 8 {
        return None;
    }
    let mut values = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let len = usize::from(take(tail, 1)?[0]);
        values.push(std::str::from_utf8(take(tail, len)?).ok()?.to_owned());
    }
    Some(values)
}
pub const COMMAND_TYPE_BLESSINGS_HOLDINGS: u32 = 6330;
pub const MAX_HOLDINGS_REPLY_BYTES: usize = 1 + 8 * (1 + 128 + 2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holding {
    pub key: String,
    pub held: bool,
    pub store_copies: u8,
}

pub fn encode_holdings(holdings: &[Holding]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let names: Vec<_> = holdings.iter().map(|row| row.key.clone()).collect();
    keys(&mut out, &names)?;
    for row in holdings {
        out.extend_from_slice(&[u8::from(row.held), row.store_copies]);
    }
    Some(out)
}

pub fn decode_holdings(bytes: &[u8]) -> Option<Vec<Holding>> {
    if bytes.len() > MAX_HOLDINGS_REPLY_BYTES {
        return None;
    }
    let mut tail = bytes;
    let names = read_keys(&mut tail)?;
    let (rows, rest) = tail.as_chunks::<2>();
    if !rest.is_empty() || rows.len() != names.len() {
        return None;
    }
    let holdings = names
        .into_iter()
        .zip(rows)
        .map(|(key, &[held, store_copies])| {
            Some(Holding {
                key,
                held: match held {
                    0 => false,
                    1 => true,
                    _ => return None,
                },
                store_copies,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    (encode_holdings(&holdings)?.as_slice() == bytes).then_some(holdings)
}

impl Snapshot {
    pub fn encode(&self) -> Option<Vec<u8>> {
        if self.history.len() > MAX_HISTORY
            || self.experience_protection_percent > 100
            || self.skill_protection_percent > 100
        {
            return None;
        }
        let forecast = self.forecast.encode()?;
        let mut out = vec![SELECTOR, forecast.len() as u8];
        out.extend_from_slice(&forecast);
        out.extend_from_slice(&[
            self.experience_protection_percent,
            self.skill_protection_percent,
        ]);
        keys(&mut out, &self.blessings)?;
        out.push(self.history.len() as u8);
        for row in &self.history {
            if row.at_unix_ms > self.forecast.observed_at_unix_ms
                || row.at_unix_ms > i64::MAX as u64
                || row.blessings.is_empty()
            {
                return None;
            }
            out.extend_from_slice(&row.at_unix_ms.to_le_bytes());
            out.push(u8::from(row.acquired));
            keys(&mut out, &row.blessings)?;
        }
        // Optional additive trailer; decoders continue to accept snapshots without it.
        out.push(self.history.len() as u8);
        for row in &self.history {
            match &row.location {
                Some(location) if !location.is_empty() && location.len() <= 128 => {
                    out.push(location.len() as u8);
                    out.extend_from_slice(location);
                }
                None => out.push(0),
                Some(_) => return None,
            }
        }
        Some(out)
    }
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > 24576 {
            return None;
        }
        let mut tail = bytes;
        if take(&mut tail, 1)? != [SELECTOR] {
            return None;
        }
        let len = usize::from(take(&mut tail, 1)?[0]);
        let forecast = Forecast::decode(take(&mut tail, len)?)?;
        let experience_protection_percent = take(&mut tail, 1)?[0];
        let skill_protection_percent = take(&mut tail, 1)?[0];
        let blessings = read_keys(&mut tail)?;
        let count = take(&mut tail, 1)?[0];
        if usize::from(count) > MAX_HISTORY {
            return None;
        }
        let mut history = Vec::with_capacity(usize::from(count));
        for _ in 0..count {
            let at_unix_ms = u64::from_le_bytes(take(&mut tail, 8)?.try_into().ok()?);
            let acquired = match take(&mut tail, 1)?[0] {
                0 => false,
                1 => true,
                _ => return None,
            };
            history.push(HistoryEntry {
                at_unix_ms,
                acquired,
                blessings: read_keys(&mut tail)?,
                location: None,
            });
        }
        let has_locations = !tail.is_empty();
        if has_locations {
            if usize::from(take(&mut tail, 1)?[0]) != history.len() {
                return None;
            }
            for row in &mut history {
                let len = usize::from(take(&mut tail, 1)?[0]);
                row.location = (len > 0)
                    .then(|| take(&mut tail, len).map(ToOwned::to_owned))
                    .flatten();
                if len > 0 && row.location.is_none() {
                    return None;
                }
            }
        }
        let value = Self {
            forecast,
            blessings,
            experience_protection_percent,
            skill_protection_percent,
            history,
        };
        if !tail.is_empty() {
            return None;
        }
        let canonical = value.encode()?;
        if (has_locations && canonical != bytes)
            || (!has_locations
                && (canonical.len() != bytes.len() + 1 + value.history.len()
                    || !canonical.starts_with(bytes)))
        {
            return None;
        }
        Some(value)
    }
}

#[cfg(test)]
mod snapshot_tests {
    use super::*;

    #[test]
    fn blessing_history_location_round_trips_and_legacy_is_accepted() -> Result<(), &'static str> {
        let forecast = Forecast {
            observed_at_unix_ms: 20,
            level: 1,
            experience: 0,
            regular_blessings: 0,
            twist: false,
            promotion_benefit: false,
            red_or_black: false,
            adventurer: false,
            pve: super::super::protection::Scenario {
                experience_lost: 0,
                equipment_per_mille: 0,
                container_per_mille: 0,
                consumption: super::super::protection::Consumption::Keep,
                amulet_consumed: false,
            },
            pvp: None,
        };
        let snapshot = Snapshot {
            forecast,
            blessings: Vec::new(),
            experience_protection_percent: 0,
            skill_protection_percent: 100,
            history: vec![HistoryEntry {
                at_unix_ms: 10,
                acquired: true,
                blessings: vec!["oteryn:blessing.test".into()],
                location: Some(vec![1, 2, 3]),
            }],
        };
        let bytes = snapshot.encode().ok_or("encode")?;
        assert_eq!(Snapshot::decode(&bytes).ok_or("decode")?, snapshot);
        let legacy = &bytes[..bytes.len() - 5];
        assert_eq!(
            Snapshot::decode(legacy).ok_or("legacy decode")?.history[0].location,
            None
        );
        Ok(())
    }
}

#[cfg(test)]
mod holdings_tests {
    use super::*;

    #[test]
    fn blessing_holdings_codec_keeps_store_copies_separate() -> Result<(), &'static str> {
        let rows = [
            Holding {
                key: "oteryn:blessing.spiritual_shielding".into(),
                held: true,
                store_copies: 0,
            },
            Holding {
                key: "oteryn:blessing.twist_of_fate".into(),
                held: false,
                store_copies: 2,
            },
        ];
        let mut bytes = encode_holdings(&rows).ok_or("holdings encoding")?;
        assert_eq!(
            decode_holdings(&bytes)
                .ok_or("holdings decoding")?
                .as_slice(),
            &rows
        );
        let flags = bytes.len() - 4;
        bytes[flags] = 2;
        assert!(decode_holdings(&bytes).is_none());
        assert!(encode_holdings(&[rows[1].clone(), rows[0].clone()]).is_none());
        Ok(())
    }
}
