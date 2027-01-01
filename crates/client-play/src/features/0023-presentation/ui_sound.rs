//! Local sounds derived from confirmed protocol events, played from the original recordings.
use super::SoundChannel;
use crate::play::{PlayLink, PlayView, mailbox};
use oteryn_session::{
    ChatLine, ItemMoveDestination, ItemMoveOutcome, ServerMessage, SessionEvent,
    item_movement::EquipmentSlot,
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiSound {
    Interaction,
    /// A button in the title bar of a side widget.
    Window,
    Party,
    Vip,
    Chat,
    /// Speech near the character.
    Local,
    PartyMessage,
    Guild,
    Global,
    Npc,
    Private,
    PrivateWithoutTab,
    System,
    VipLeft,
    Advance,
    Potion,
    /// An item put down in its new place; the recording depends on the place.
    Moved(Landing),
}
/// Where a moved item landed, as far as the recordings tell the places apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landing {
    Bag,
    Ground,
    Head,
    Neck,
    Body,
    Hand,
    Legs,
    Feet,
    Finger,
    Ammo,
}
impl UiSound {
    /// The recording of the original client, by the number of its sound catalogue.
    pub fn recording(self) -> u32 {
        match self {
            Self::Interaction => 2774,
            Self::Window => 2785,
            Self::Vip => 2807,
            Self::VipLeft => 2806,
            Self::Advance => 2772,
            Self::Potion => 2787,
            Self::Moved(place) => match place {
                Landing::Bag => 2786,
                Landing::Neck => 2788,
                Landing::Body => 2789,
                Landing::Hand => 2790,
                Landing::Ground => 2794,
                Landing::Legs => 2795,
                Landing::Head => 2796,
                Landing::Ammo => 2797,
                Landing::Finger => 2798,
                Landing::Feet => 2801,
            },
            Self::Party | Self::PartyMessage => 2778,
            Self::PrivateWithoutTab => 2783,
            Self::System => 2777,
            Self::Chat
            | Self::Local
            | Self::Guild
            | Self::Global
            | Self::Npc
            | Self::Private => 2782,
        }
    }
    /// The volume and switch the sound obeys.
    pub fn channel(self) -> SoundChannel {
        match self {
            Self::Moved(_) => SoundChannel::MoveItem,
            Self::Potion => SoundChannel::Eating,
            _ => SoundChannel::Ui,
        }
    }
    /// The sound of a move the server has confirmed.
    pub(in crate::play) fn moved(
        destination: ItemMoveDestination,
        outcome: ItemMoveOutcome,
    ) -> Option<Self> {
        (outcome == ItemMoveOutcome::Moved).then_some(Self::Moved(match destination {
            ItemMoveDestination::MainBackpack | ItemMoveDestination::Container(..) => Landing::Bag,
            ItemMoveDestination::Ground(_) => Landing::Ground,
            ItemMoveDestination::Equipment(slot) => match slot {
                EquipmentSlot::Head => Landing::Head,
                EquipmentSlot::Necklace => Landing::Neck,
                EquipmentSlot::Armor => Landing::Body,
                EquipmentSlot::RightHand | EquipmentSlot::LeftHand => Landing::Hand,
                EquipmentSlot::Legs => Landing::Legs,
                EquipmentSlot::Feet => Landing::Feet,
                EquipmentSlot::Ring => Landing::Finger,
                EquipmentSlot::Ammo => Landing::Ammo,
            },
        }))
    }
    /// The tone heard when the installed sounds lack the recording.
    pub fn frequency(self) -> f32 {
        match self {
            Self::Interaction | Self::Window | Self::Potion | Self::Moved(_) => 440.0,
            Self::Party => 660.0,
            Self::Vip | Self::VipLeft | Self::Advance => 880.0,
            Self::PartyMessage => 660.0,
            Self::Guild
            | Self::Global
            | Self::Npc
            | Self::Private
            | Self::PrivateWithoutTab
            | Self::System
            | Self::Local
            | Self::Chat => 550.0,
        }
    }
}
pub(in crate::play) fn observe(mailbox: &mut mailbox::Mailbox, events: &[SessionEvent]) {
    for event in events {
        let cue = match event {
            SessionEvent::ChatLine(delta)
                if !mailbox.chat.console.communication.visible(&delta.value) =>
            {
                None
            }
            SessionEvent::ChatLine(delta) => match &delta.value {
                ChatLine::Local { .. } => Some(UiSound::Local),
                ChatLine::Party { .. } => Some(UiSound::PartyMessage),
                ChatLine::Guild(_) => Some(UiSound::Guild),
                ChatLine::Room {
                    room: oteryn_session::ChatRoom::World,
                    ..
                } => Some(UiSound::Global),
                // The player's own message, which the server sends back, is no news.
                ChatLine::Private { speaker_name, .. }
                    if !mailbox.party.own_character_name.is_empty()
                        && speaker_name
                            .eq_ignore_ascii_case(&mailbox.party.own_character_name) =>
                {
                    None
                }
                ChatLine::Private { speaker_name, .. } => {
                    let open = mailbox.chat.console.channels.iter().any(|tab| matches!(tab,
                        oteryn_client_ui::chat::ChannelTab::Conversation(name) if name.eq_ignore_ascii_case(speaker_name)));
                    Some(if open {
                        UiSound::Private
                    } else {
                        UiSound::PrivateWithoutTab
                    })
                }
                ChatLine::System { .. } | ChatLine::Dropped => None,
                _ => Some(UiSound::Chat),
            },
            SessionEvent::ServerMessage(delta)
                if matches!(delta.value, ServerMessage::Advance(_)) =>
            {
                Some(UiSound::Advance)
            }
            SessionEvent::ServerMessage(_) => Some(UiSound::System),
            SessionEvent::NpcConversation(delta) if !delta.value.lines.is_empty() => {
                Some(UiSound::Npc)
            }
            SessionEvent::OpenContainer(_) | SessionEvent::NpcConversation(_) => {
                Some(UiSound::Interaction)
            }
            SessionEvent::VipPresence(delta) => {
                let mut announce = None;
                for entry in &delta.value.entries {
                    let old = mailbox.ui_vip_status.insert(entry.entry, entry.status);
                    if entry.announce && old != Some(entry.status) {
                        match entry.status {
                            oteryn_session::VipPresenceStatus::Unconfirmed => {}
                            // A friend who comes is heard before one who leaves.
                            oteryn_session::VipPresenceStatus::Offline => {
                                announce = announce.or(Some(UiSound::VipLeft));
                            }
                            _ => announce = Some(UiSound::Vip),
                        }
                    }
                }
                mailbox
                    .ui_vip_status
                    .retain(|id, _| delta.value.entries.iter().any(|entry| entry.entry == *id));
                announce
            }
            _ => None,
        };
        if let Some(cue) = cue {
            hear(mailbox, cue);
        }
    }
}
pub(in crate::play) fn hear(mailbox: &mut mailbox::Mailbox, cue: UiSound) {
    if mailbox.ui_sounds.len() < 32 {
        mailbox.ui_sounds.push(cue);
    }
}
impl PlayView {
    pub(in crate::play) fn poll_ui_sounds(&mut self, link: &PlayLink) {
        let incoming = std::mem::take(&mut mailbox::lock(&link.mailbox).ui_sounds);
        let available = 32usize.saturating_sub(self.ui_sounds.len());
        self.ui_sounds.extend(incoming.into_iter().take(available));
    }
    /// The player pressed a control of the window itself.
    pub fn hear_click(&mut self, title_bar: bool) {
        if self.ui_sounds.len() < 32 {
            self.ui_sounds.push(if title_bar {
                UiSound::Window
            } else {
                UiSound::Interaction
            });
        }
    }
    pub fn take_ui_sounds(&mut self) -> Vec<UiSound> {
        let audio = self.preferences().audio;
        std::mem::take(&mut self.ui_sounds)
            .into_iter()
            .filter_map(|cue| {
                let (tone, enabled) = match cue {
                    UiSound::PartyMessage => {
                        (UiSound::Party, audio.party_messages && audio.ui_sounds[3])
                    }
                    UiSound::Local => (UiSound::Chat, audio.local_chat && audio.ui_sounds[3]),
                    UiSound::Guild => (UiSound::Chat, audio.guild && audio.ui_sounds[3]),
                    UiSound::Global => (UiSound::Chat, audio.global && audio.ui_sounds[3]),
                    UiSound::Npc => (UiSound::Chat, audio.npc && audio.ui_sounds[3]),
                    UiSound::Private => (UiSound::Chat, audio.private && audio.ui_sounds[3]),
                    UiSound::PrivateWithoutTab => {
                        (cue, audio.private_without_tab && audio.ui_sounds[3])
                    }
                    UiSound::System => (cue, audio.system && audio.ui_sounds[3]),
                    UiSound::Advance => (cue, audio.system && audio.ui_sounds[3]),
                    // Their own switch and volume are applied when they play.
                    UiSound::Moved(_) => (cue, audio.move_item),
                    UiSound::Potion => (cue, audio.eating),
                    UiSound::Interaction | UiSound::Window => (cue, audio.ui_sounds[0]),
                    UiSound::Party => (cue, audio.ui_sounds[1]),
                    UiSound::Vip | UiSound::VipLeft => (cue, audio.ui_sounds[2]),
                    UiSound::Chat => (cue, audio.ui_sounds[3]),
                };
                (enabled && !audio.muted).then_some(tone)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_own_private_message_that_comes_back_is_silent() {
        let (link, _commands, _outbox) = crate::play::play_channel();
        link.party_own_character("Alice");
        let line = |speaker: &str| {
            SessionEvent::ChatLine(oteryn_session::AppliedDelta {
                server_sequence: 1,
                base_revision: 0,
                new_revision: 1,
                value: ChatLine::Private {
                    speaker_name: speaker.into(),
                    text: "Hello".into(),
                },
            })
        };
        let mut mailbox = mailbox::lock(&link.mailbox);
        observe(&mut mailbox, &[line("Alice")]);
        assert!(mailbox.ui_sounds.is_empty());
        observe(&mut mailbox, &[line("Bo")]);
        assert_eq!(mailbox.ui_sounds.len(), 1);
    }

    #[test]
    fn a_confirmed_move_sounds_by_its_place_and_a_refused_one_is_silent() {
        let onto = |slot| {
            UiSound::moved(ItemMoveDestination::Equipment(slot), ItemMoveOutcome::Moved)
                .map(UiSound::recording)
        };
        assert_eq!(EquipmentSlot::ALL.map(onto), [
            Some(2796),
            Some(2788),
            Some(2789),
            Some(2790),
            Some(2790),
            Some(2795),
            Some(2801),
            Some(2798),
            Some(2797),
        ]);
        let bag = ItemMoveDestination::MainBackpack;
        assert_eq!(
            UiSound::moved(bag, ItemMoveOutcome::Moved),
            Some(UiSound::Moved(Landing::Bag))
        );
        assert_eq!(UiSound::moved(bag, ItemMoveOutcome::NoRoom), None);
        assert_eq!(UiSound::Moved(Landing::Bag).channel(), SoundChannel::MoveItem);
    }
}
