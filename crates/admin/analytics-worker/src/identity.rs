use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use uuid::Uuid;

pub(crate) struct Identity {
    mac: Hmac<Sha256>,
    pub(crate) epoch: i64,
}

impl Identity {
    pub(crate) fn new(key: [u8; 32], epoch: i64) -> Option<Self> {
        if epoch <= 0 || key == [0; 32] {
            return None;
        }
        let mac = Hmac::new_from_slice(&key).ok()?;
        Some(Self { mac, epoch })
    }

    fn mac(&self, purpose: &[u8], parts: &[&[u8]]) -> [u8; 32] {
        let mut mac = self.mac.clone();
        mac.update(b"oteryn-admin-analytics-v1\0");
        mac.update(&self.epoch.to_be_bytes());
        mac.update(purpose);
        mac.update(b"\0");
        for part in parts {
            mac.update(part);
        }
        mac.finalize().into_bytes().into()
    }

    pub(crate) fn key_check(&self) -> [u8; 32] {
        self.mac(b"key-check", &[])
    }

    pub(crate) fn actor(&self, kind: &str, id: Uuid) -> [u8; 32] {
        self.mac(kind.as_bytes(), &[id.as_bytes()])
    }

    pub(crate) fn session(
        &self,
        stream: Uuid,
        session: Uuid,
        generation: u64,
        character: Uuid,
    ) -> [u8; 32] {
        self.mac(
            b"session",
            &[
                stream.as_bytes(),
                session.as_bytes(),
                &generation.to_be_bytes(),
                character.as_bytes(),
            ],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pseudonyms_separate_epoch_actor_kind_and_session_generation() -> Result<(), &'static str> {
        let first = Identity::new([1; 32], 1).ok_or("first epoch")?;
        let next = Identity::new([1; 32], 2).ok_or("next epoch")?;
        let a = Uuid::from_u128(9);
        let s = Uuid::from_u128(11);
        assert_eq!(first.actor("account", a), first.actor("account", a));
        assert_ne!(first.actor("account", a), next.actor("account", a));
        assert_ne!(first.actor("account", a), first.actor("character", a));
        assert_ne!(first.session(s, s, 1, a), first.session(s, s, 2, a));
        Ok(())
    }
}
