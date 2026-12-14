//! Replay the exact TLS frame bodies through the same native session and typing reducer.
use super::*;

const REFERENCE: &str = "s19-reference.json";
const STREAMS: [&str; 3] = ["s19-sender.bin", "s19-observer.bin", "s19-relog.bin"];

#[derive(serde::Serialize, serde::Deserialize)]
struct Reference {
    head: String,
    sender_character: [u8; 16],
    observer_character: [u8; 16],
    sender_identity: [u8; 16],
    sender_generation: u64,
    sender_name: String,
}

fn head() -> TestResult<String> {
    if !std::process::Command::new("git")
        .args(["diff", "--quiet", "HEAD", "--"])
        .status()?
        .success()
    {
        return Err("S19 capture or replay requires an exact clean checkout".into());
    }
    let output = std::process::Command::new("git")
        .args(["rev-parse", "--verify", "HEAD"])
        .output()?;
    let value = std::str::from_utf8(&output.stdout)?.trim();
    if !output.status.success() || value.len() != 40 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("S19 cannot resolve checkout HEAD".into());
    }
    Ok(value.to_owned())
}

pub(super) fn capture(clients: &SeamClients<'_>, sender: &Speaker, streams: [Vec<u8>; 3]) -> TestResult {
    let Some(directory) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return Ok(());
    };
    let directory = Path::new(&directory);
    // The reference binds the live sender's join actor to its durable character name.
    let reference = Reference {
        head: head()?,
        sender_character: clients.characters[SENDER],
        observer_character: clients.characters[OBSERVER],
        sender_identity: sender.entity.identity,
        sender_generation: sender.entity.generation,
        sender_name: sender.name.clone(),
    };
    for (name, bytes) in STREAMS.into_iter().zip(streams) {
        std::fs::write(directory.join(name), bytes)?;
    }
    std::fs::write(directory.join(REFERENCE), serde_json::to_vec(&reference)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_dev_client::native_session::Admission;
    use std::io::Cursor;

    #[test]
    fn e2e_s19_observer_typing_replay() -> TestResult {
        // A route-less Rust suite has no live capture. The replay gate requires the
        // verified-head marker below, which this early return cannot emit.
        let Some(directory) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
            return Ok(());
        };
        std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
            let run = || -> TestResult {
                tokio::runtime::Builder::new_current_thread().enable_all().build()?
                    .block_on(replay(Path::new(&directory)))
            };
            run().map_err(|error| error.to_string())
        })?.join().map_err(|_| "S19 replay thread panicked")??;
        Ok(())
    }

    async fn admit(bytes: Vec<u8>, character: [u8; 16]) -> TestResult<Session<impl SessionStream>> {
        let session = Session::admit(
            tokio::io::join(Cursor::new(bytes), tokio::io::sink()),
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: CharacterId::decode(&character)?,
                // Playback discards outgoing requests; no admission credential is captured.
                admission_material: b"read-only-wire-replay",
                client_build_id: "oteryn-dev-client/s19-replay",
                supported_capabilities: CAPABILITIES,
                deadline: WIRE_DEADLINE,
            },
        ).await?;
        assert_eq!(session.selected_capabilities(), CAPABILITIES);
        Ok(session)
    }

    async fn through_logout(client: &mut Session<impl SessionStream>) -> TestResult<Vec<SessionEvent>> {
        let logout = client.logout().await?;
        assert_eq!(logout.result, Some(LogoutResult::Accepted));
        Ok(client.take_events())
    }

    fn verify_set(
        events: impl Iterator<Item = SessionEvent>,
        speaker: ChatSpeaker,
        expected: &[bool],
        receipts: Option<&[GatedCommandResult]>,
    ) -> TestResult {
        if receipts.is_some_and(|receipts| receipts.len() != expected.len()) {
            return Err("S19 replay needs one sender receipt per expected typing update".into());
        }
        let mut proof = TypingProof::default();
        let mut actual = events.filter_map(typing_delta);
        for (index, &typing) in expected.iter().enumerate() {
            let delta = actual
                .next()
                .ok_or_else(|| format!("S19 replay missing typing={typing}"))?;
            if let Some(receipts) = receipts {
                let receipt = &receipts[index];
                if receipts
                    .get(index + 1)
                    .is_some_and(|next| delta.server_sequence >= next.server_sequence)
                {
                    return Err(format!(
                        "S19 replay typing for command {} followed the next receipt",
                        receipt.command_id
                    )
                    .into());
                }
                proof.transition_after(delta, speaker, typing, receipt.server_sequence)?;
            } else {
                proof.transition(delta, speaker, typing)?;
            }
        }
        if actual.next().is_some() {
            return Err("S19 replay contains extra typing deltas".into());
        }
        Ok(())
    }

    async fn replay(directory: &Path) -> TestResult {
        let reference: Reference =
            serde_json::from_slice(&std::fs::read(directory.join(REFERENCE))?)?;
        let game_head = head()?;
        assert_eq!(
            reference.head, game_head,
            "S19 capture belongs to another commit"
        );
        let [sender, before, after] = STREAMS.map(|name| std::fs::read(directory.join(name)));
        let expected = Speaker {
            entity: EntityRef {
                identity: reference.sender_identity,
                generation: reference.sender_generation,
            },
            name: reference.sender_name,
        };
        let speaker = expected.on_wire()?;

        let mut sender = admit(sender?, reference.sender_character).await?;
        assert_eq!(Speaker::from_admission(&sender, expected.name.clone())?, expected);
        say_marker(&mut sender, CHAT_MARKER).await?;
        let mut receipts = Vec::new();
        for typing in BEFORE_RELOG {
            receipts.push(set_typing(&mut sender, typing).await?);
        }
        say_marker(&mut sender, OFFLINE_MARKER).await?;
        say_marker(&mut sender, CHAT_MARKER).await?;
        for typing in AFTER_RELOG {
            receipts.push(set_typing(&mut sender, typing).await?);
        }
        let expected_sender = [BEFORE_RELOG.as_slice(), AFTER_RELOG.as_slice()].concat();
        let events = through_logout(&mut sender).await?;
        let mut chat = events.iter().filter(|event| matches!(event, SessionEvent::ChatLine(_))).cloned();
        assert!(clean_through_marker(&mut chat, &expected, OFFLINE_MARKER)?);
        verify_set(
            events.into_iter(),
            speaker,
            &expected_sender,
            Some(&receipts),
        )?;

        let mut before = admit(before?, reference.observer_character).await?;
        expected.visible_to(&before)?;
        let mut events = through_logout(&mut before).await?.into_iter();
        assert!(clean_through_marker(&mut events, &expected, CHAT_MARKER)?, "S19 replay is missing the first observer chat marker");
        verify_set(events, speaker, &BEFORE_RELOG, None)?;

        let mut after = admit(after?, reference.observer_character).await?;
        assert_ne!(
            before.join_snapshot().game_session_id,
            after.join_snapshot().game_session_id
        );
        expected.visible_to(&after)?;
        let mut events = through_logout(&mut after).await?.into_iter();
        assert!(
            clean_through_marker(&mut events, &expected, CHAT_MARKER)?,
            "S19 replay is missing the relog chat marker"
        );
        verify_set(events, speaker, &AFTER_RELOG, None)?;
        println!("QUALIFICATION_REPLAY_HEAD={game_head}");
        Ok(())
    }
}
