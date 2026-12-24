//! Replays the Grizzly Adams conversation the W15c client row captures through the dialogue panel.
use super::*;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn unhex(hex: &str) -> TestResult<Vec<u8>> {
    if hex == "-" {
        return Ok(Vec::new());
    }
    (0..hex.len())
        .step_by(2)
        .map(|at| {
            let pair = hex.get(at..at + 2).ok_or("odd hex")?;
            Ok(u8::from_str_radix(pair, 16)?)
        })
        .collect()
}

fn utf8(hex: &str) -> TestResult<String> {
    Ok(String::from_utf8(unhex(hex)?)?)
}

/// The panel side of one captured talk: the request, the server's `Ok` and its conversation delta.
fn talk(panel: &mut DialoguePanel, fields: &[&str]) -> TestResult {
    let [text, disposition, conversation, shown] = fields else {
        return Err(format!("talk line: {fields:?}").into());
    };
    assert_eq!(*disposition, "Ok");
    let npc = EntityRef {
        identity: [1; 16],
        generation: 1,
    };
    let text = utf8(text)?;
    request(panel, npc, &text).ok_or("panel built no command")?;
    panel.result(NpcIntentDisposition::Ok);
    if *conversation != "-" {
        let decoded = npc_service::decode_npc_conversation(&unhex(conversation)?)
            .map_err(|error| format!("conversation: {error:?}"))?;
        panel.apply(decoded);
    }
    assert_eq!(panel_text(panel), utf8(shown)?, "{text}");
    Ok(())
}

fn replay(capture: &str) -> TestResult {
    let mut panel = DialoguePanel {
        selected: true,
        ..Default::default()
    };
    let mut talks = 0;
    for line in capture.lines() {
        let fields: Vec<&str> = line.split(' ').collect();
        let Some(("talk", rest)) = fields.split_first().map(|(op, rest)| (*op, rest)) else {
            return Err(format!("capture line: {line}").into());
        };
        talk(&mut panel, rest)?;
        talks += 1;
    }
    assert!(talks > 0, "the capture holds no talk");
    Ok(())
}

/// A conversation delta built with the production encoder.
fn talk_line(text: &str, reply: &str) -> TestResult<String> {
    let payload = npc_service::encode_npc_conversation(&npc_service::NpcConversation {
        open: None,
        lines: vec![reply.to_owned()],
    })
    .map_err(|error| format!("encode: {error:?}"))?;
    let hex = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    Ok(format!(
        "talk {} Ok {} {}\n",
        hex(text.as_bytes()),
        hex(&payload),
        hex(reply.as_bytes())
    ))
}

fn fixture() -> TestResult<String> {
    talk_line(
        "hi",
        "Would you like to join the Paw and Fur - Hunting Elite?",
    )
}

#[test]
fn e2e_w15c_replays_the_npc_exchanges() -> TestResult {
    match std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        Some(directory) => replay(&std::fs::read_to_string(
            std::path::Path::new(&directory).join("w15c-exchanges.txt"),
        )?),
        None => replay(&fixture()?),
    }
}
