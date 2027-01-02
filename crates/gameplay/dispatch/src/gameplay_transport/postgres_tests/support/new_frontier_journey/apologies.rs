use super::*;

pub(super) async fn retry(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    npc: EntityRef,
    name: &str,
    approach: Position,
) -> TestResult {
    use NpcIntentDisposition::Ok as Spoken;
    let (word, gift) = match name {
        "angus" => ("plea", 10011),
        "humgolf" => ("bluff", 10026),
        "leeland" => ("bluff", 10028),
        "telas" => ("threaten", 10027),
        "wyrdin" => ("threaten", 10025),
        _ => return Err("unexpected supporter".into()),
    };
    let path = format!("mission05/{name}");
    say(owner, a, npc, &["hi", "farmine", word], Spoken).await?;
    state(h, 14, (&path, 2), 0).await?;
    assert_eq!(carried(h, gift).await?, 0);
    say(
        owner,
        a,
        npc,
        &["hi", "farmine", "yes"],
        NpcIntentDisposition::Rejected,
    )
    .await?;
    state(h, 14, (&path, 2), 0).await?;
    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("gift fence")?;
    super::super::quest_world_callbacks_fixtures::input_item(
        owner,
        fence.item_fence(),
        &oteryn_gameplay_quests::quest::world_callbacks::Offering {
            position: approach,
            item: format!("oteryn:item.tibia.i{gift}"),
            count: 1,
        },
        91000 + u64::from(gift),
        true,
    )
    .await?;
    let id = say(owner, a, npc, &["hi", "farmine", "yes"], Spoken).await?;
    state(h, 14, (&path, 1), 0).await?;
    let payload = encode_npc_talk_intent(&NpcTalkIntent {
        npc_actor: npc,
        text: "yes".into(),
    })
    .map_err(debug)?;
    let replay = wire(owner, a, id, 7, payload).await?;
    assert_eq!(
        oteryn_protocol_oteryn::npc_service::decode_npc_intent_result(&replay).map_err(debug)?,
        Spoken
    );
    assert_eq!(carried(h, gift).await?, 0);
    state(h, 14, (&path, 1), 0).await
}
