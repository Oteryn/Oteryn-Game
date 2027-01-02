//! Capability 804: the active content revision that an Appearance Change must name.
use super::Context;
use super::wire::{Fields, Result, bound, bytes, context, text};

pub const CAPABILITY_APPEARANCE_CONTENT_REVISION_V1: u32 = 804;
pub const STATE_DOMAIN_APPEARANCE_CONTENT_REVISION: u32 = 105;
pub const SNAPSHOT_TYPE_APPEARANCE_CONTENT_REVISION_V1: u32 = 1;
/// The same limit as `Change` field 6.
pub const MAX_CONTENT_REVISION_BYTES: usize = 128;
/// Two 32-byte digests with two bytes of framing each, and the text with three.
pub const MAX_APPEARANCE_CONTENT_REVISION_PAYLOAD: usize =
    2 * (2 + 32) + 3 + MAX_CONTENT_REVISION_BYTES;

/// The revision of the content that the catalogue of the same join was built from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentRevision {
    pub context: Context,
    pub content_revision: String,
}

impl ContentRevision {
    pub fn encode(&self) -> Result<Vec<u8>> {
        text(self.content_revision.as_bytes(), MAX_CONTENT_REVISION_BYTES)?;
        let mut output = Vec::new();
        context(&mut output, self.context);
        bytes(&mut output, 3, self.content_revision.as_bytes());
        bound(output, MAX_APPEARANCE_CONTENT_REVISION_PAYLOAD)
    }

    pub fn decode(input: &[u8]) -> Result<Self> {
        let fields = Fields::read(
            input,
            MAX_APPEARANCE_CONTENT_REVISION_PAYLOAD,
            &[2, 2, 2],
            &[],
        )?;
        Ok(Self {
            context: fields.context()?,
            content_revision: text(fields.b(3)?, MAX_CONTENT_REVISION_BYTES)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::AppearanceError;
    use super::*;

    fn revision(content_revision: String) -> ContentRevision {
        ContentRevision {
            context: Context {
                content_generation: [1; 32],
                cosmetics_digest: [2; 32],
            },
            content_revision,
        }
    }

    fn raw(generation: &[u8], digest: &[u8], content_revision: &[u8]) -> Vec<u8> {
        let mut output = Vec::new();
        bytes(&mut output, 1, generation);
        bytes(&mut output, 2, digest);
        bytes(&mut output, 3, content_revision);
        output
    }

    #[test]
    fn content_revision_round_trips_at_both_bounds() -> Result<()> {
        for length in [1, 9, MAX_CONTENT_REVISION_BYTES] {
            let value = revision("r".repeat(length));
            let encoded = value.encode()?;
            assert_eq!(
                encoded,
                raw(&[1; 32], &[2; 32], value.content_revision.as_bytes())
            );
            assert_eq!(ContentRevision::decode(&encoded)?, value);
        }
        assert_eq!(
            revision("r".repeat(MAX_CONTENT_REVISION_BYTES))
                .encode()?
                .len(),
            MAX_APPEARANCE_CONTENT_REVISION_PAYLOAD
        );
        Ok(())
    }

    #[test]
    fn content_revision_refuses_what_a_change_refuses() {
        for refused in [
            String::new(),
            "r".repeat(MAX_CONTENT_REVISION_BYTES + 1),
            "r\n1".to_owned(),
        ] {
            assert!(revision(refused.clone()).encode().is_err());
            assert!(ContentRevision::decode(&raw(&[1; 32], &[2; 32], refused.as_bytes())).is_err());
        }
        assert_eq!(
            ContentRevision::decode(&raw(&[1; 32], &[2; 32], &[0xff])),
            Err(AppearanceError::Malformed)
        );
    }

    #[test]
    fn content_revision_layout_is_strict() -> Result<()> {
        let encoded = revision("r1".to_owned()).encode()?;
        for end in 0..encoded.len() {
            assert!(ContentRevision::decode(&encoded[..end]).is_err(), "{end}");
        }
        assert!(ContentRevision::decode(&raw(&[1; 31], &[2; 32], b"r1")).is_err());
        assert!(ContentRevision::decode(&raw(&[1; 32], &[2; 33], b"r1")).is_err());
        for field in [3, 4] {
            let mut extended = encoded.clone();
            bytes(&mut extended, field, b"r1");
            assert_eq!(
                ContentRevision::decode(&extended),
                Err(AppearanceError::Malformed)
            );
        }
        Ok(())
    }
}
