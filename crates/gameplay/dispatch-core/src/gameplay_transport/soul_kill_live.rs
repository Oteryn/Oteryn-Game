//! Core part of `gameplay_transport::soul_kill_live`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::promotion_login::PromotionSnapshot;
use crate::domain::CharacterId;
use crate::spell::soul_window::SoulWindowChange;
use oteryn_gameplay_characters::soul::SoulKillHook;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// The latest unapplied soul hook of each Character.
#[derive(Default)]
pub struct SoulKills(Mutex<BTreeMap<CharacterId, SoulKillHook>>);

impl SoulKills {
    /// The current owner's last unapplied hook follows its Character. Publishing
    /// kill effects and transferring them are serialized by the same scope lane
    /// and Character revision; retry with no source hook leaves newer target work.
    pub fn transfer_activity(&self, destination: &Self, character: CharacterId) -> Result<(), ()> {
        if std::ptr::eq(self, destination) {
            return Ok(());
        }
        let mut source = self.0.lock().map_err(|_| ())?;
        let mut target = destination.0.lock().map_err(|_| ())?;
        if let Some(hook) = source.remove(&character) {
            target.insert(character, hook);
        }
        Ok(())
    }

    /// A `NoHook` award leaves an earlier hook in place.
    pub fn mark(&self, hooks: impl IntoIterator<Item = (CharacterId, SoulKillHook)>) {
        if let Ok(mut marked) = self.0.lock() {
            for (character, hook) in hooks {
                if hook != SoulKillHook::NoHook {
                    marked.insert(character, hook);
                }
            }
        }
    }

    pub fn pending_for(&self, character: CharacterId) -> bool {
        self.0
            .lock()
            .is_ok_and(|marked| marked.contains_key(&character))
    }

    /// An eligible open hook stays queued until promotion can be observed.
    pub fn take_change_with(
        &self,
        character: CharacterId,
        promotion: PromotionSnapshot,
        settle_unknown_open: impl FnOnce(u32) -> bool,
    ) -> Result<Option<SoulWindowChange>, ()> {
        let Ok(mut marked) = self.0.lock() else {
            return Ok(None);
        };
        let change = match marked.get(&character).copied() {
            Some(SoulKillHook::OpenWindow { seconds }) => match promotion {
                PromotionSnapshot::Known(promoted) => {
                    Some(SoulWindowChange::Open { seconds, promoted })
                }
                PromotionSnapshot::Unknown if settle_unknown_open(seconds) => None,
                PromotionSnapshot::Unknown => return Err(()),
            },
            Some(SoulKillHook::CloseWindow) => Some(SoulWindowChange::Close),
            Some(SoulKillHook::NoHook) | None => return Ok(None),
        };
        marked.remove(&character);
        Ok(change)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl SoulKills {
    pub fn take_change(
        &self,
        character: CharacterId,
        promotion: PromotionSnapshot,
    ) -> Result<Option<SoulWindowChange>, ()> {
        self.take_change_with(character, promotion, |_| false)
    }
}
