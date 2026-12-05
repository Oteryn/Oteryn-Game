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
    if values.len() > 9 {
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
    if count > 9 {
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
pub const ADVENTURERS_BLESSING_KEY: &str = "oteryn:blessing.adventurers_blessing";
const HOLDINGS_ELIGIBILITY_EXTENSION: u8 = 0xff;
pub const MAX_HOLDINGS_REPLY_BYTES: usize = 1 + 9 * (1 + 128 + 2) + 2 + 9;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Eligibility {
    /// The current Character and World policy permit this blessing.
    pub eligible: bool,
    /// The blessing currently protects the Character.
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holding {
    pub key: String,
    pub held: bool,
    pub store_copies: u8,
    /// Added after the original holdings payload. `None` decodes legacy replies.
    pub eligibility: Option<Eligibility>,
}

pub fn encode_holdings(holdings: &[Holding]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let names: Vec<_> = holdings.iter().map(|row| row.key.clone()).collect();
    keys(&mut out, &names)?;
    for row in holdings {
        out.extend_from_slice(&[u8::from(row.held), row.store_copies]);
    }
    if holdings.iter().any(|row| row.eligibility.is_some()) {
        if holdings.iter().any(|row| row.eligibility.is_none()) {
            return None;
        }
        out.extend_from_slice(&[HOLDINGS_ELIGIBILITY_EXTENSION, holdings.len() as u8]);
        for row in holdings {
            let eligibility = row.eligibility?;
            out.push(u8::from(eligibility.eligible) | (u8::from(eligibility.active) << 1));
        }
    }
    Some(out)
}

pub fn decode_holdings(bytes: &[u8]) -> Option<Vec<Holding>> {
    if bytes.len() > MAX_HOLDINGS_REPLY_BYTES {
        return None;
    }
    let mut tail = bytes;
    let names = read_keys(&mut tail)?;
    let row_bytes = take(&mut tail, names.len().checked_mul(2)?)?;
    let (rows, rest) = row_bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    let eligibility = if tail.is_empty() {
        vec![None; names.len()]
    } else {
        if take(&mut tail, 1)?[0] != HOLDINGS_ELIGIBILITY_EXTENSION
            || usize::from(take(&mut tail, 1)?[0]) != names.len()
        {
            return None;
        }
        let flags = take(&mut tail, names.len())?;
        flags
            .iter()
            .map(|flag| {
                (*flag <= 3).then_some(Some(Eligibility {
                    eligible: flag & 1 != 0,
                    active: flag & 2 != 0,
                }))
            })
            .collect::<Option<Vec<_>>>()?
    };
    let holdings = names
        .into_iter()
        .zip(rows.iter().zip(eligibility))
        .map(|(key, (&[held, store_copies], eligibility))| {
            Some(Holding {
                key,
                held: match held {
                    0 => false,
                    1 => true,
                    _ => return None,
                },
                store_copies,
                eligibility,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    (tail.is_empty() && encode_holdings(&holdings)?.as_slice() == bytes).then_some(holdings)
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
            });
        }
        let value = Self {
            forecast,
            blessings,
            experience_protection_percent,
            skill_protection_percent,
            history,
        };
        if !tail.is_empty() || value.encode()? != bytes {
            return None;
        }
        Some(value)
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
                eligibility: Some(Eligibility {
                    eligible: true,
                    active: true,
                }),
            },
            Holding {
                key: "oteryn:blessing.twist_of_fate".into(),
                held: false,
                store_copies: 2,
                eligibility: Some(Eligibility {
                    eligible: false,
                    active: false,
                }),
            },
        ];
        let mut bytes = encode_holdings(&rows).ok_or("holdings encoding")?;
        assert_eq!(
            decode_holdings(&bytes)
                .ok_or("holdings decoding")?
                .as_slice(),
            &rows
        );
        let flags = 1 + rows.iter().map(|row| 1 + row.key.len()).sum::<usize>();
        bytes[flags] = 2;
        assert!(decode_holdings(&bytes).is_none());
        assert!(encode_holdings(&[rows[1].clone(), rows[0].clone()]).is_none());
        Ok(())
    }

    #[test]
    fn blessing_holdings_codec_accepts_legacy_payload_without_eligibility()
    -> Result<(), &'static str> {
        let rows = [Holding {
            key: "oteryn:blessing.the_spiritual_shielding".into(),
            held: false,
            store_copies: 0,
            eligibility: None,
        }];
        let bytes = encode_holdings(&rows).ok_or("legacy holdings encoding")?;
        assert_eq!(
            decode_holdings(&bytes).ok_or("legacy holdings decoding")?,
            rows
        );
        Ok(())
    }
}
