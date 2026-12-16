//! Explicit account Friends consent, separate from character VIP consent.
use super::*;
pub(super) async fn replay_account(
    tx: &mut Transaction<'_, Postgres>,
    fence: &CurrentCharacterItemFence,
    command: u64,
    request: &Value,
) -> Result<Option<Value>> {
    let row=sqlx::query("SELECT uuid_send(character_id) AS actor,request,result FROM game_account_friend_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric")
        .bind(fence.game_session_id.as_bytes().as_slice()).bind(command.to_string()).fetch_optional(&mut **tx).await?;
    row.map(|row| {
        Ok(
            if row.try_get::<Vec<u8>, _>("actor")? == fence.character_id.as_bytes().as_slice()
                && row.try_get::<Value, _>("request")? == *request
            {
                row.try_get("result")?
            } else {
                rejected()
            },
        )
    })
    .transpose()
}
pub(super) async fn execute(
    tx: &mut Transaction<'_, Postgres>,
    write: &VipWrite,
    unavailable: bool,
) -> Result<Value> {
    if write.request["valid"] != true {
        return Ok(rejected());
    }
    let actor = write.fence.character_id.as_bytes().as_slice();
    let world = write.fence.runtime_scope.world_id();
    // Resolve current ownership from the fenced actor, never from VipWrite.account.
    let row=sqlx::query("SELECT uuid_send(account_id) AS account,name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid").bind(actor).bind(world.as_bytes().as_slice()).fetch_one(&mut **tx).await?;
    let account: Vec<u8> = row.try_get("account")?;
    let name: String = row.try_get("name")?;
    let number = write.request["number"].as_u64().unwrap_or(0);
    let text = write.request["text"].as_str().unwrap_or("").trim();
    if write.operation == Operation::FriendPublicMain {
        // Every fresh VIP operation registers recovery, so the reply is retained too.
        let result = public_main(tx, text).await?;
        retain_result(tx, write, &result).await?;
        return Ok(result);
    }
    let session = write.fence.game_session_id.as_bytes().as_slice();
    let mut target = None;
    let mut target_name = String::new();
    if matches!(
        write.operation,
        Operation::FriendInvite | Operation::FriendInvitationBlock
    ) {
        if let Some((peer, resolved_name)) = sqlx::query_as::<_, (Vec<u8>, String)>(
            "SELECT uuid_send(c.account_id), c.name
             FROM game_character_name_reservations n
             JOIN game_character_roots c USING (character_id)
             WHERE n.name_key = game_character_name_key($1)
               AND c.name_key = n.name_key AND c.lifecycle = 1
               AND NOT game_account_closure_detached(c.character_id)",
        )
        .bind(text)
        .fetch_optional(&mut **tx)
        .await?
        {
            target = Some(peer);
            target_name = resolved_name;
        }
    } else if matches!(
        write.operation,
        Operation::FriendAccept
            | Operation::FriendRevoke
            | Operation::FriendReject
            | Operation::FriendGroup
    ) {
        target = sqlx::query_scalar(
            "SELECT CASE WHEN r.left_account = encode($3,'hex')::uuid
                         THEN uuid_send(r.right_account) ELSE uuid_send(r.left_account) END
             FROM game_account_friend_handles h JOIN game_account_friends r ON r.id = h.relation_id
             WHERE h.game_session_id = encode($1,'hex')::uuid AND h.character_id = encode($2,'hex')::uuid
               AND h.handle = $4 AND encode($3,'hex')::uuid IN (r.left_account, r.right_account)",
        )
        .bind(session)
        .bind(actor)
        .bind(&account)
        .bind(number as i64)
        .fetch_optional(&mut **tx)
        .await?;
    }
    sqlx::query("SELECT account_id FROM game_character_account_guards WHERE account_id=encode($1,'hex')::uuid OR account_id=encode($2,'hex')::uuid ORDER BY account_id FOR UPDATE")
        .bind(&account).bind(target.as_deref()).fetch_all(&mut **tx).await?;
    if write.operation == Operation::FriendsQuery {
        let result = query(tx, write, &account, number).await?;
        retain_result(tx, write, &result).await?;
        return Ok(result);
    }
    let mut code = if unavailable { 9 } else { 1 };
    if code == 1 {
        sqlx::query("INSERT INTO game_account_social_profiles(account_id) VALUES(encode($1,'hex')::uuid) ON CONFLICT DO NOTHING")
            .bind(&account).execute(&mut **tx).await?;
        let tokens: i16 = sqlx::query_scalar(
            "UPDATE game_account_social_profiles
             SET tokens = least(20, tokens + greatest(0, (floor(extract(epoch FROM clock_timestamp()))::bigint - rate_at)/3)),
                 rate_at = rate_at + greatest(0, (floor(extract(epoch FROM clock_timestamp()))::bigint - rate_at)/3)*3
             WHERE account_id = encode($1,'hex')::uuid RETURNING tokens",
        ).bind(&account).fetch_one(&mut **tx).await?;
        if tokens == 0 {
            code = 8;
        } else {
            sqlx::query("UPDATE game_account_social_profiles SET tokens=tokens-1 WHERE account_id=encode($1,'hex')::uuid")
                .bind(&account).execute(&mut **tx).await?;
            match write.operation {
                Operation::MainCharacter => {
                    sqlx::query("UPDATE game_account_social_profiles SET main_character=encode($2,'hex')::uuid WHERE account_id=encode($1,'hex')::uuid")
                        .bind(&account).bind(actor).execute(&mut **tx).await?;
                }
                Operation::FriendDisclosure => {
                    let groups: Vec<i16> = serde_json::from_value(write.request["groups"].clone())
                        .map_err(|_| DurabilityError::Unavailable)?;
                    sqlx::query("UPDATE game_account_social_profiles SET public_main=$2,share_groups=$3 WHERE account_id=encode($1,'hex')::uuid")
                        .bind(&account).bind(number == 1).bind(groups).execute(&mut **tx).await?;
                }
                Operation::FriendInvite => {
                    code = match target.as_deref().filter(|peer| *peer != account) {
                        Some(peer) => invite(tx, &account, peer, &name, &target_name).await?,
                        None => 2,
                    };
                }
                Operation::FriendInvitationBlock => {
                    code = match target.as_deref().filter(|peer| *peer != account) {
                        Some(peer) => set_invitation_block(tx, &account, peer, number == 1).await?,
                        None => 2,
                    };
                }
                Operation::FriendAccept
                | Operation::FriendReject
                | Operation::FriendRevoke
                | Operation::FriendGroup => {
                    let relation: Option<(i64, bool, bool)> = if target.is_some() {
                        sqlx::query_as(
                            "SELECT r.id, r.accepted, r.requester=encode($3,'hex')::uuid
                             FROM game_account_friend_handles h JOIN game_account_friends r ON r.id=h.relation_id
                             WHERE h.game_session_id=encode($1,'hex')::uuid AND h.character_id=encode($2,'hex')::uuid
                               AND h.handle=$4 AND encode($3,'hex')::uuid IN(r.left_account,r.right_account)
                             FOR UPDATE OF r",
                        ).bind(session).bind(actor).bind(&account).bind(number as i64).fetch_optional(&mut **tx).await?
                    } else {
                        None
                    };
                    if let Some((id, accepted, sender)) = relation {
                        match write.operation {
                            Operation::FriendGroup if accepted => {
                                let group = write.request["groups"][0]
                                    .as_i64()
                                    .ok_or(DurabilityError::Unavailable)?
                                    as i16;
                                sqlx::query(
                                    "UPDATE game_account_friends SET
                                         left_group = CASE WHEN left_account=encode($2,'hex')::uuid THEN $3 ELSE left_group END,
                                         right_group = CASE WHEN right_account=encode($2,'hex')::uuid THEN $3 ELSE right_group END
                                     WHERE id=$1",
                                ).bind(id).bind(&account).bind(group).execute(&mut **tx).await?;
                            }
                            Operation::FriendAccept if !sender && !accepted => {
                                sqlx::query(
                                    "UPDATE game_account_friends SET accepted=true WHERE id=$1",
                                )
                                .bind(id)
                                .execute(&mut **tx)
                                .await?;
                            }
                            Operation::FriendRevoke => {
                                delete_relation(tx, id).await?;
                            }
                            Operation::FriendReject if !sender && !accepted => {
                                delete_relation(tx, id).await?;
                            }
                            _ => code = 10,
                        }
                    } else {
                        code = 7;
                    }
                }
                _ => code = 10,
            }
        }
    }
    let result = json!({"code":code,"revision":0,"number":0,"wait":if code==8 {3}else{0}});
    retain_result(tx, write, &result).await?;
    Ok(result)
}

/// The session-keyed receipt also retains the exact query projection and issued handles.
pub(super) async fn retain_result(
    tx: &mut Transaction<'_, Postgres>,
    write: &VipWrite,
    result: &Value,
) -> Result<()> {
    sqlx::query("INSERT INTO game_account_friend_receipts(game_session_id,command_id,character_id,request,result) VALUES(encode($1,'hex')::uuid,$2::text::numeric,encode($3,'hex')::uuid,$4,$5)").bind(write.fence.game_session_id.as_bytes().as_slice()).bind(write.command.to_string()).bind(write.fence.character_id.as_bytes().as_slice()).bind(&write.request).bind(result).execute(&mut **tx).await?;
    Ok(())
}

async fn query(
    tx: &mut Transaction<'_, Postgres>,
    write: &VipWrite,
    account: &[u8],
    after: u64,
) -> Result<Value> {
    let session = write.fence.game_session_id.as_bytes().as_slice();
    let actor = write.fence.character_id.as_bytes().as_slice();
    let rows = sqlx::query_scalar::<_, i64>(
        "SELECT r.id FROM game_account_friends r
         WHERE encode($1,'hex')::uuid IN (r.left_account, r.right_account)
           AND NOT EXISTS (
               SELECT 1 FROM game_account_friend_handles h
               WHERE h.game_session_id=encode($2,'hex')::uuid AND h.relation_id=r.id
           )
         ORDER BY r.id LIMIT 26",
    )
    .bind(account)
    .bind(session)
    .fetch_all(&mut **tx)
    .await?;
    if !rows.is_empty() {
        sqlx::query("INSERT INTO game_account_friend_handle_counters(game_session_id) VALUES(encode($1,'hex')::uuid) ON CONFLICT DO NOTHING")
            .bind(session).execute(&mut **tx).await?;
        let start: i64 = sqlx::query_scalar(
            "UPDATE game_account_friend_handle_counters SET next_handle=next_handle+$2
             WHERE game_session_id=encode($1,'hex')::uuid RETURNING next_handle-$2",
        )
        .bind(session)
        .bind(rows.len() as i64)
        .fetch_one(&mut **tx)
        .await?;
        sqlx::query(
            "INSERT INTO game_account_friend_handles(game_session_id,character_id,handle,relation_id)
             SELECT encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3::bigint+ordinality-1, relation_id
             FROM unnest($4::bigint[]) WITH ORDINALITY AS relations(relation_id, ordinality)",
        ).bind(session).bind(actor).bind(start).bind(rows).execute(&mut **tx).await?;
    }
    let profile = sqlx::query_as::<_, (Option<String>, bool, Vec<i16>)>(
        "SELECT c.name, p.public_main, p.share_groups
         FROM game_account_social_profiles p
         LEFT JOIN game_character_roots c ON c.character_id=p.main_character
             AND c.account_id=p.account_id AND c.lifecycle=1
             AND NOT game_account_closure_detached(c.character_id)
         WHERE p.account_id=encode($1,'hex')::uuid",
    )
    .bind(account)
    .fetch_optional(&mut **tx)
    .await?;
    let (main, public_main, share_groups) = profile.unwrap_or_else(|| (None, false, vec![1, 2, 3]));

    let rows = sqlx::query(
        "SELECT h.handle, r.accepted, r.requester=viewer.id AS sender,
                CASE WHEN r.requester=viewer.id THEN r.target_name ELSE r.requester_name END AS name,
                CASE WHEN r.left_account=viewer.id THEN r.left_group ELSE r.right_group END AS friend_group,
                c.name AS main
         FROM game_account_friend_handles h
         JOIN game_account_friends r ON r.id=h.relation_id
         CROSS JOIN (SELECT encode($3,'hex')::uuid AS id) viewer
         LEFT JOIN game_account_social_profiles p
             ON p.account_id=CASE WHEN r.left_account=viewer.id THEN r.right_account ELSE r.left_account END
         LEFT JOIN game_character_roots c ON c.character_id=p.main_character
             AND c.account_id=p.account_id AND c.lifecycle=1
             AND NOT game_account_closure_detached(c.character_id)
             AND (p.public_main OR (r.accepted AND
                  (CASE WHEN r.left_account=viewer.id THEN r.right_group ELSE r.left_group END)=ANY(p.share_groups)))
         WHERE h.game_session_id=encode($1,'hex')::uuid AND h.character_id=encode($2,'hex')::uuid
           AND viewer.id IN (r.left_account,r.right_account) AND h.handle>$4
         ORDER BY h.handle LIMIT 26",
    ).bind(session).bind(actor).bind(account).bind(after as i64).fetch_all(&mut **tx).await?;
    let next = if rows.len() == 26 {
        rows[24].try_get::<i64, _>("handle")?
    } else {
        0
    };
    let mut friends = Vec::new();
    for row in rows.into_iter().take(25) {
        friends.push(json!({"handle":row.try_get::<i64,_>("handle")?,"name":row.try_get::<String,_>("name")?,"group":row.try_get::<i16,_>("friend_group")?,"main_character":row.try_get::<Option<String>,_>("main")?,"state":if row.try_get::<bool,_>("accepted")? {"friend"}else if row.try_get::<bool,_>("sender")? {"outgoing"}else{"incoming"}}));
    }
    Ok(
        json!({"code":1,"revision":0,"number":0,"wait":0,"view":{"account_friends":friends,"main_character":main,"next_friend":next,"public_main":public_main,"share_groups":share_groups}}),
    )
}

async fn invite(
    tx: &mut Transaction<'_, Postgres>,
    account: &[u8],
    peer: &[u8],
    name: &str,
    target_name: &str,
) -> Result<u8> {
    let blocked: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_account_friend_invitation_blocks
                        WHERE account_id=encode($2,'hex')::uuid AND blocked_account_id=encode($1,'hex')::uuid)",
    ).bind(account).bind(peer).fetch_one(&mut **tx).await?;
    if blocked {
        return Ok(10);
    }
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM (
             SELECT 1 FROM game_account_friends
             WHERE left_account IN (encode($1,'hex')::uuid,encode($2,'hex')::uuid)
                OR right_account IN (encode($1,'hex')::uuid,encode($2,'hex')::uuid)
             LIMIT 200
         ) AS participating",
    )
    .bind(account)
    .bind(peer)
    .fetch_one(&mut **tx)
    .await?;
    if count >= 200 {
        return Ok(4);
    }
    let inserted = sqlx::query(
        "INSERT INTO game_account_friends(left_account,right_account,requester,requester_name,target_name)
         VALUES(least(encode($1,'hex')::uuid,encode($2,'hex')::uuid),
                greatest(encode($1,'hex')::uuid,encode($2,'hex')::uuid),encode($1,'hex')::uuid,$3,$4)
         ON CONFLICT DO NOTHING",
    ).bind(account).bind(peer).bind(name).bind(target_name).execute(&mut **tx).await?.rows_affected();
    Ok(if inserted == 0 { 3 } else { 1 })
}

async fn set_invitation_block(
    tx: &mut Transaction<'_, Postgres>,
    account: &[u8],
    peer: &[u8],
    block: bool,
) -> Result<u8> {
    if block {
        let allowed: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM game_account_friend_invitation_blocks
                            WHERE account_id=encode($1,'hex')::uuid AND blocked_account_id=encode($2,'hex')::uuid)
                 OR NOT EXISTS (SELECT 1 FROM game_account_friend_invitation_blocks
                                WHERE account_id=encode($1,'hex')::uuid LIMIT 1 OFFSET 199)",
        ).bind(account).bind(peer).fetch_one(&mut **tx).await?;
        if !allowed {
            return Ok(4);
        }
        sqlx::query(
            "INSERT INTO game_account_friend_invitation_blocks(account_id,blocked_account_id)
             VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid) ON CONFLICT DO NOTHING",
        )
        .bind(account)
        .bind(peer)
        .execute(&mut **tx)
        .await?;
        sqlx::query(
            "DELETE FROM game_account_friends
             WHERE left_account=least(encode($1,'hex')::uuid,encode($2,'hex')::uuid)
               AND right_account=greatest(encode($1,'hex')::uuid,encode($2,'hex')::uuid)
               AND requester=encode($2,'hex')::uuid AND NOT accepted",
        )
        .bind(account)
        .bind(peer)
        .execute(&mut **tx)
        .await?;
    } else {
        sqlx::query(
            "DELETE FROM game_account_friend_invitation_blocks
             WHERE account_id=encode($1,'hex')::uuid AND blocked_account_id=encode($2,'hex')::uuid",
        )
        .bind(account)
        .bind(peer)
        .execute(&mut **tx)
        .await?;
    }
    Ok(1)
}

async fn delete_relation(tx: &mut Transaction<'_, Postgres>, id: i64) -> Result<()> {
    sqlx::query("DELETE FROM game_account_friends WHERE id=$1")
        .bind(id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn public_main(tx: &mut Transaction<'_, Postgres>, name: &str) -> Result<Value> {
    let main: Option<String> = sqlx::query_scalar(
        "SELECT main.name FROM game_character_name_reservations n
         JOIN game_character_roots target USING (character_id)
         JOIN game_account_social_profiles p ON p.account_id=target.account_id AND p.public_main
         JOIN game_character_roots main ON main.character_id=p.main_character
             AND main.account_id=p.account_id AND main.lifecycle=1
             AND NOT game_account_closure_detached(main.character_id)
         WHERE n.name_key=game_character_name_key($1)
           AND target.name_key=n.name_key AND target.lifecycle=1
           AND NOT game_account_closure_detached(target.character_id)",
    )
    .bind(name)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(json!({"code":1,"revision":0,"number":0,"wait":0,"view":{"public_main_character":main}}))
}
