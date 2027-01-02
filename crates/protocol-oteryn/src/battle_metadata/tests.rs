use super::*;

#[test]
fn actor_query_opt_in_preserves_generation_and_never_encodes_an_owner() -> Result<(), &'static str>
{
    let pet = EntityRef {
        identity: [2; 16],
        generation: 7,
    };
    let row = PlayerMetadata {
        entity: pet,
        vocation: None,
        same_guild: None,
    };
    let query = encode_actor_query(&[pet]).ok_or("query")?;
    assert_eq!(decode_filter_query(&query), Some((vec![pet], true)));
    assert!(decode_query(&query).is_none());
    let reply = encode_actor_reply(&[row], &[pet]).ok_or("reply")?;
    assert_eq!(reply.len(), 27);
    assert_eq!(decode_actor_reply(&reply), Some((vec![row], vec![pet])));
    assert!(decode_reply(&reply).is_none());
    assert!(
        encode_actor_reply(
            &[row],
            &[EntityRef {
                generation: 8,
                ..pet
            }]
        )
        .is_none()
    );
    let mut invalid = reply;
    invalid[25] = 1;
    assert!(decode_actor_reply(&invalid).is_none());
    Ok(())
}
#[test]
fn battle_metadata_codec_is_bounded_and_preserves_generation_and_unknowns()
-> Result<(), &'static str> {
    let entity = |id| EntityRef {
        identity: [id; 16],
        generation: 7,
    };
    let query = vec![entity(1), entity(2)];
    assert_eq!(
        decode_query(&encode_query(&query).ok_or("encode")?),
        Some(query.clone())
    );
    let rows = vec![
        PlayerMetadata {
            entity: entity(1),
            vocation: Some(4),
            same_guild: Some(true),
        },
        PlayerMetadata {
            entity: entity(2),
            vocation: None,
            same_guild: None,
        },
    ];
    let payload = encode_reply(&rows).ok_or("reply")?;
    assert_eq!(decode_reply(&payload), Some(rows));
    assert!(encode_query(&[query[0], query[0]]).is_none());
    assert!(encode_query(&vec![entity(1); 17]).is_none());
    assert!(
        encode_query(&[EntityRef {
            generation: 0,
            ..entity(1)
        }])
        .is_none()
    );
    let mut invalid = payload.clone();
    invalid[25] = 6;
    assert!(decode_reply(&invalid).is_none());
    assert!(decode_reply(&payload[..payload.len() - 1]).is_none());
    assert!(decode_query(&[17]).is_none());
    Ok(())
}
