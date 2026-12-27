//! Capability 493 `CHAT_PRIVATE_ECHO_V1`: the sender of an accepted private line receives it back
//! as line kind 2 with field 12 `recipient_name`. The echo is queued only after the World relay
//! accepted the line (`ChatDisposition::Ok`), carries the sender's admitted name and the text as
//! the relay carried it, and goes out on the sender's next CHAT refresh, never to anyone else.
#[cfg(test)]
use super::*;
#[cfg(test)]
#[allow(unused_imports)]
use crate::chat::EGRESS_MAX_LINES;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::chat::line_extended::PrivateEcho;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::expect_used, reason = "test fixtures")]
mod tests {
    use super::*;

    const BASE: SemanticTimeMicros = SemanticTimeMicros::from_micros(1_000_000);

    fn session_of(tag: u8) -> GameSessionId {
        GameSessionId::decode(&[
            0x01, 0x90, 0x00, 0x00, 0x00, tag, 0x70, 0x00, 0x80, 0x00, 0, 0, 0, 0, 0, tag,
        ])
        .expect("session")
    }

    #[test]
    fn an_accepted_private_line_echoes_to_its_sender_only_with_the_recipient() {
        let chat = ChatRuntime::default();
        let (sender, other) = (session_of(0x41), session_of(0x42));
        chat.admit(sender, "Aldric", BASE);
        chat.admit(other, "Bryn", BASE);
        assert!(chat.push_private_echo(sender, "Bryn", "  hello  "));
        assert_eq!(
            chat.next_private_echo(sender),
            Some(PrivateEcho {
                speaker_name: "Aldric".into(),
                recipient_name: "Bryn".into(),
                text: "hello".into(),
            })
        );
        assert_eq!(chat.next_private_echo(sender), None);
        assert_eq!(chat.next_private_echo(other), None);
        // An unknown session, an empty text or a name that is no Character name queue nothing.
        assert!(!chat.push_private_echo(session_of(0x43), "Bryn", "hello"));
        assert!(!chat.push_private_echo(sender, "Bryn", "   "));
        assert!(!chat.push_private_echo(sender, "", "hello"));
        assert_eq!(chat.next_private_echo(sender), None);
    }

    #[test]
    fn the_echo_queue_is_bounded_and_dropped_on_reconnect() {
        let chat = ChatRuntime::default();
        let sender = session_of(0x44);
        chat.admit(sender, "Aldric", BASE);
        for index in 0..=EGRESS_MAX_LINES {
            assert!(chat.push_private_echo(sender, "Bryn", &format!("line {index}")));
        }
        // The oldest echo gave way to the newest.
        assert_eq!(
            chat.next_private_echo(sender).map(|echo| echo.text),
            Some("line 1".to_owned())
        );
        let mut left = 1;
        while chat.next_private_echo(sender).is_some() {
            left += 1;
        }
        assert_eq!(left, EGRESS_MAX_LINES);
        // A replacement snapshot drops undelivered echoes, as it drops undelivered lines.
        assert!(chat.push_private_echo(sender, "Bryn", "before"));
        chat.refresh(sender);
        assert_eq!(chat.next_private_echo(sender), None);
        assert!(chat.push_private_echo(sender, "Bryn", "again"));
        chat.admit(sender, "Aldric", BASE);
        assert_eq!(chat.next_private_echo(sender), None);
        assert!(chat.push_private_echo(sender, "Bryn", "last"));
        chat.forget(sender);
        assert_eq!(chat.next_private_echo(sender), None);
    }
}
