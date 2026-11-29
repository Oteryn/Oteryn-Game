//! P16 replay: the real Eremo blessing dialogue payloads applied through the production
//! `DialoguePanel::request` and `DialoguePanel::apply` (conversation decoded by
//! `npc_service::decode_npc_conversation`, exactly as the client transport does).
use super::*;
use sha2::{Digest, Sha256};

type Error = Box<dyn std::error::Error>;

struct Replay {
    greeting: Vec<u8>,
    quote: Vec<u8>,
    answer: Vec<u8>,
    expected: String,
}

fn value<'a>(text: &'a str, key: &str) -> Result<&'a str, Error> {
    text.lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .ok_or_else(|| format!("expected line {key} absent").into())
}

fn identity(text: &str) -> Result<[u8; 16], Error> {
    if text.len() != 32 {
        return Err("identity hex has the wrong length".into());
    }
    let mut out = [0u8; 16];
    for (index, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16)?;
    }
    Ok(out)
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn load() -> Result<Replay, Error> {
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("P16 capture directory absent")?;
    let root = std::path::Path::new(&root);
    let expected = std::fs::read_to_string(root.join("p16-expected.txt"))?;
    let binding = std::env::var("OTERYN_P16_CAPTURE_BINDING")?;
    if format!(
        "{}:{}",
        value(&expected, "binding")?,
        digest(expected.as_bytes())
    ) != binding
    {
        return Err("P16 replay capture/run binding mismatch".into());
    }
    let read = |name| -> Result<Vec<u8>, Error> {
        let bytes = std::fs::read(root.join(format!("p16-{name}.bin")))?;
        if digest(&bytes) != value(&expected, name)? {
            return Err(format!("P16 {name} capture digest mismatch").into());
        }
        Ok(bytes)
    };
    Ok(Replay {
        greeting: read("greeting")?,
        quote: read("quote")?,
        answer: read("answer")?,
        expected,
    })
}

fn decode(bytes: &[u8]) -> Result<npc_service::NpcConversation, Error> {
    npc_service::decode_npc_conversation(bytes).map_err(|e| format!("{e:?}").into())
}

#[test]
#[ignore = "Requires the fresh P16 node-boot capture"]
fn p16_dialogue_replay() -> Result<(), Error> {
    let replay = load()?;
    let npc = EntityRef {
        identity: identity(value(&replay.expected, "npc_identity")?)?,
        generation: value(&replay.expected, "npc_generation")?.parse()?,
    };
    let mut panel = DialoguePanel {
        selected: true,
        ..DialoguePanel::default()
    };
    for (text, bytes, expected) in [
        (
            "hi",
            &replay.greeting,
            "Welcome to my little garden, adventurer Eremo Visitor!",
        ),
        (
            "solitude",
            &replay.quote,
            "Would you like to receive that protection for a sacrifice of 2000 gold, child?",
        ),
        (
            "no",
            &replay.answer,
            "Fine. You are free to decline my offer.",
        ),
    ] {
        let intent = panel.request(npc, text).ok_or("talk request refused")?;
        assert_eq!((intent.npc_actor, intent.text.as_str()), (npc, text));
        assert!(panel.pending);
        panel.apply(decode(bytes)?);
        assert_eq!(panel.lines, [expected]);
        assert_eq!(panel.text(), expected);
        assert!(!panel.pending);
        assert_eq!(panel.target, Some(npc));
    }

    Ok(())
}
