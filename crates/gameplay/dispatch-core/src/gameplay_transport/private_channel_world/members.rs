//! Core part of `gameplay_transport::private_channel_world::members`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::private_channel::ChannelMember;
use crate::durability::private_channel::JoinedChannel;
use oteryn_protocol_oteryn::chat::line_extended::ChannelNotice;
use oteryn_protocol_oteryn::chat::line_extended::ChannelNoticeKind;
use oteryn_protocol_oteryn::chat::private_channel::ChatChannelList;
use oteryn_protocol_oteryn::chat::private_channel_extended::ChannelListExtension;
use oteryn_protocol_oteryn::chat::private_channel_extended::ChannelParticipants;
use oteryn_protocol_oteryn::chat::private_channel_extended::MAX_JOINED_PRIVATE_CHANNELS;
use oteryn_protocol_oteryn::chat::private_channel_extended::MAX_PRIVATE_CHANNEL_PARTICIPANTS;

fn listed(list: &ChatChannelList, channel_id: u16) -> bool {
    list.own_channel == Some(channel_id)
        || list
            .invited
            .iter()
            .any(|invited| invited.channel_id == channel_id)
}

/// Fields 4 (capability 494) and 5 (capability 495) of the list: the listed channels the session
/// is in, ascending, and the joined members of each, in the read's name order.
pub fn extension(
    list: &ChatChannelList,
    joined: &[JoinedChannel],
    members: &[ChannelMember],
    joined_selected: bool,
    participants_selected: bool,
) -> ChannelListExtension {
    let mut extension = ChannelListExtension::default();
    if joined_selected {
        let mut ids: Vec<u16> = joined
            .iter()
            .map(|interest| interest.channel_id)
            .filter(|channel_id| listed(list, *channel_id))
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids.truncate(MAX_JOINED_PRIVATE_CHANNELS);
        extension.joined = ids;
    }
    if participants_selected {
        for member in members
            .iter()
            .filter(|member| member.joined && listed(list, member.channel_id))
        {
            let len = extension.participants.len();
            match extension.participants.last_mut() {
                Some(entry) if entry.channel_id == member.channel_id => {
                    if entry.names.len() < MAX_PRIVATE_CHANNEL_PARTICIPANTS {
                        entry.names.push(member.name.clone());
                    }
                }
                Some(entry) if entry.channel_id > member.channel_id => {}
                _ if len < MAX_JOINED_PRIVATE_CHANNELS => {
                    extension.participants.push(ChannelParticipants {
                        channel_id: member.channel_id,
                        names: vec![member.name.clone()],
                    });
                }
                _ => {}
            }
        }
    }
    extension
}

/// The sessions of the other joined members `before` shows: the read reports which of them are
/// still participants, so a removed row tells an exclusion from a logout.
pub fn probe(viewer: [u8; 16], before: &[ChannelMember]) -> Vec<[u8; 16]> {
    let mut sessions: Vec<[u8; 16]> = before
        .iter()
        .filter(|member| member.joined && member.session != viewer)
        .map(|member| member.session)
        .collect();
    sessions.sort_unstable();
    sessions.dedup();
    sessions
}

/// The notices between two reads, for the channels (and epochs) the viewer is in at both: each
/// other member that joined, left (or whose session ended or dropped capability 80), or was
/// excluded (its membership row is gone while its session still participates). Per channel,
/// ascending: departures in the earlier read's order, then arrivals in the later read's order.
pub fn notices(
    viewer: [u8; 16],
    before: &[ChannelMember],
    after: &[ChannelMember],
    active: &[[u8; 16]],
) -> Vec<ChannelNotice> {
    if before == after {
        return Vec::new();
    }
    let inside = |rows: &[ChannelMember], channel_id: u16, epoch: u64| {
        rows.iter().any(|row| {
            row.session == viewer
                && row.channel_id == channel_id
                && row.epoch == epoch
                && row.joined
        })
    };
    let find = |rows: &[ChannelMember], member: &ChannelMember| {
        rows.iter()
            .find(|row| {
                row.channel_id == member.channel_id
                    && row.epoch == member.epoch
                    && row.session == member.session
            })
            .map(|row| row.joined)
    };
    let mut channels: Vec<(u16, u64)> = after
        .iter()
        .filter(|row| row.session == viewer && row.joined)
        .map(|row| (row.channel_id, row.epoch))
        .filter(|(channel_id, epoch)| inside(before, *channel_id, *epoch))
        .collect();
    channels.sort_unstable();
    channels.dedup();
    let mut out = Vec::new();
    for (channel_id, epoch) in channels {
        let other = |row: &ChannelMember| {
            row.channel_id == channel_id
                && row.epoch == epoch
                && row.session != viewer
                && row.joined
        };
        for member in before.iter().filter(|row| other(row)) {
            let kind = match find(after, member) {
                Some(true) => continue,
                Some(false) => ChannelNoticeKind::Left,
                None if active.contains(&member.session) => ChannelNoticeKind::Excluded,
                None => ChannelNoticeKind::Left,
            };
            out.push(ChannelNotice {
                channel_id,
                kind,
                name: member.name.clone(),
            });
        }
        for member in after.iter().filter(|row| other(row)) {
            if find(before, member) != Some(true) {
                out.push(ChannelNotice {
                    channel_id,
                    kind: ChannelNoticeKind::Joined,
                    name: member.name.clone(),
                });
            }
        }
    }
    out
}
