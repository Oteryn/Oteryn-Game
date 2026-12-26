//! Capabilities 494 and 495: the list extension and the member notices of the private channels a
//! session is in. Pure functions of two consecutive durable member reads; the reads themselves
//! (`read_private_channel_members`) prove the session fence and hold the World lock.
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::private_channel::{ChannelMember, JoinedChannel};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::chat::line_extended::{ChannelNotice, ChannelNoticeKind};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::chat::private_channel::ChatChannelList;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::chat::private_channel_extended::{
    ChannelListExtension, ChannelParticipants,
};

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::private_channel_world::members::{extension, notices, probe};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::expect_used, reason = "test fixtures")]
mod tests {
    use super::*;
    use oteryn_protocol_oteryn::chat::ChatRoomSet;
    use oteryn_protocol_oteryn::chat::private_channel::InvitedChannel;

    const VIEWER: [u8; 16] = [1; 16];
    const BRYN: [u8; 16] = [2; 16];
    const CORA: [u8; 16] = [3; 16];

    fn member(session: [u8; 16], name: &str, joined: bool) -> ChannelMember {
        ChannelMember {
            channel_id: 100,
            epoch: 7,
            session,
            joined,
            name: name.into(),
        }
    }

    fn notice(kind: ChannelNoticeKind, name: &str) -> ChannelNotice {
        ChannelNotice {
            channel_id: 100,
            kind,
            name: name.into(),
        }
    }

    #[test]
    fn a_join_a_leave_and_an_exclusion_are_told_apart() {
        let before = vec![
            member(VIEWER, "Aldric", true),
            member(BRYN, "Bryn", true),
            member(CORA, "Cora", false),
        ];
        // Cora joins; Bryn leaves (its row stays, not joined).
        let after = vec![
            member(VIEWER, "Aldric", true),
            member(BRYN, "Bryn", false),
            member(CORA, "Cora", true),
        ];
        assert_eq!(
            notices(VIEWER, &before, &after, &[BRYN]),
            vec![
                notice(ChannelNoticeKind::Left, "Bryn"),
                notice(ChannelNoticeKind::Joined, "Cora"),
            ]
        );
        // Cora's row is gone while its session still participates: the owner excluded it.
        let excluded = vec![member(VIEWER, "Aldric", true), member(BRYN, "Bryn", false)];
        assert_eq!(
            notices(VIEWER, &after, &excluded, &probe(VIEWER, &after)),
            vec![notice(ChannelNoticeKind::Excluded, "Cora")]
        );
        // Gone with its session (logout, capability 80 dropped): it left.
        assert_eq!(
            notices(VIEWER, &after, &excluded, &[]),
            vec![notice(ChannelNoticeKind::Left, "Cora")]
        );
        // An unchanged read, the first read and the viewer's own changes notify nothing.
        assert!(notices(VIEWER, &after, &after, &[]).is_empty());
        let outside = vec![member(BRYN, "Bryn", true)];
        assert!(notices(VIEWER, &outside, &after, &[]).is_empty());
        assert!(notices(VIEWER, &after, &outside, &[]).is_empty());
        // A channel recreated under the same id is another epoch: nothing carries over.
        let recreated: Vec<ChannelMember> = after
            .iter()
            .cloned()
            .map(|mut row| {
                row.epoch = 8;
                row
            })
            .collect();
        assert!(notices(VIEWER, &before, &recreated, &[]).is_empty());
    }

    #[test]
    fn the_extension_lists_the_joined_channels_and_their_joined_members() {
        let list = ChatChannelList {
            public_rooms: ChatRoomSet::default(),
            own_channel: Some(100),
            invited: vec![InvitedChannel {
                channel_id: 200,
                owner_name: "Cora".into(),
            }],
        };
        let joined = [
            JoinedChannel {
                channel_id: 200,
                epoch: 1,
                since_micros: 5,
            },
            JoinedChannel {
                channel_id: 100,
                epoch: 7,
                since_micros: 5,
            },
        ];
        let mut members = vec![
            member(VIEWER, "Aldric", true),
            member(BRYN, "Bryn", false),
            member(CORA, "Cora", true),
        ];
        members.push(ChannelMember {
            channel_id: 200,
            epoch: 1,
            session: VIEWER,
            joined: true,
            name: "Aldric".into(),
        });
        let shown = extension(&list, &joined, &members, true, true);
        assert_eq!(shown.joined, vec![100, 200]);
        assert_eq!(
            shown.participants,
            vec![
                ChannelParticipants {
                    channel_id: 100,
                    names: vec!["Aldric".into(), "Cora".into()],
                },
                ChannelParticipants {
                    channel_id: 200,
                    names: vec!["Aldric".into()],
                },
            ]
        );
        assert_eq!(
            extension(&list, &joined, &members, false, false),
            ChannelListExtension::default()
        );
        assert!(
            extension(&list, &joined, &members, true, false)
                .participants
                .is_empty()
        );
        assert!(
            oteryn_protocol_oteryn::chat::private_channel_extended::encode_channel_list_extended(
                &list, &shown
            )
            .is_ok()
        );
    }
}
