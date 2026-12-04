#![allow(clippy::expect_used)]
use super::*;
#[test]
fn vip_codec_bounds_and_strict_decoding() {
    assert_eq!(
        decode_request(50, &[8, 12]).map(|r| r.operation),
        Ok(Operation::Query)
    );
    assert!(decode_request(48, &[8, 12]).is_err());
    assert!(decode_request(50, &[8, 12, 8, 12]).is_err());
    assert!(decode_request(50, &[8, 12, 0]).is_err());
    assert!(decode_request(48, &[8, 1, 26, 1, 255]).is_err());
    assert!(decode_request(48, &vec![0; MAX_REQUEST_BYTES + 1]).is_err());
    let mut add = vec![8, 1, 26, 5];
    add.extend(b"Alice");
    assert_eq!(decode_request(48, &add).map(|r| r.text), Ok("Alice".into()));
    for n in 0..add.len() {
        assert!(decode_request(48, &add[..n]).is_err());
    }
    assert!(encode_result(8, 1, 0, 0, "").is_err());
    assert!(encode_result(1, 1, 0, 0, &"x".repeat(MAX_RESULT_BYTES)).is_err());
    assert_eq!(encode_result(1, 7, 2, 0, "{}").map(|v| v.len()), Ok(12));
}

#[test]
fn client_codec_round_trips_server_codec() {
    let request = Request {
        operation: Operation::Edit,
        number: 7,
        text: "friend".into(),
        icon: 3,
        notify: true,
        groups: vec![2, 4],
    };
    let (kind, bytes) = encode_request(&request).expect("valid request");
    assert_eq!(decode_request(kind, &bytes), Ok(request));
    let bytes = encode_result(8, 9, 7, 2, "{\"entries\":[]}").expect("valid result");
    assert_eq!(
        decode_result(&bytes),
        Ok(ResultView {
            code: 8,
            revision: 9,
            number: 7,
            wait: 2,
            view: "{\"entries\":[]}".into()
        })
    );
}

#[test]
fn account_friend_settings_round_trip_on_the_existing_vip_commands() -> Result<(), Error> {
    for (operation, command, number, text, groups) in [
        (Operation::FriendDisclosure, 48, 0, "", vec![1, 3]),
        (Operation::FriendGroup, 48, 42, "", vec![2]),
        (Operation::FriendInvitationBlock, 48, 1, "Alice", vec![]),
        (Operation::FriendPublicMain, 50, 0, "Alice", vec![]),
    ] {
        let request = Request {
            operation,
            number,
            text: text.into(),
            icon: 0,
            notify: false,
            groups,
        };
        let (kind, bytes) = encode_request(&request)?;
        assert_eq!(kind, command);
        assert_eq!(decode_request(kind, &bytes)?, request);
        assert!(decode_request(49, &bytes).is_err());
    }

    assert!(decode_request(48, &[8, 19, 16, 2]).is_err()); // invalid public flag
    assert!(decode_request(48, &[8, 19, 16, 0, 48, 1, 48, 1]).is_err()); // duplicate group
    assert!(decode_request(48, &[8, 20, 16, 42, 48, 4]).is_err()); // invalid group
    assert!(decode_request(48, &[8, 20, 16, 42]).is_err()); // missing group
    assert!(decode_request(48, &[8, 21, 16, 1]).is_err()); // missing name
    assert!(decode_request(50, &[8, 22, 16, 0, 26, 2, b'A', b'l']).is_err());
    Ok(())
}
