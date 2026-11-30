//! W05a captures the admitted domain-40 snapshot and the original countdown frame after
//! checking the local command-ownership refusal. The mandatory replay applies the captured
//! delta through the production session domain dispatcher.
use super::*;
use sha2::{Digest, Sha256};

fn sha256_text(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(super) fn write_capture(
    client: &oteryn_dev_client::DevClientSession,
    snapshot: &[u8],
    frame: &[u8],
    sequence: u64,
    observed_sequence: u64,
    next_command: u64,
) -> TestResult<String> {
    let envelope = oteryn_protocol_oteryn::decode_wire_envelope(frame)?;
    if envelope.server_sequence() != observed_sequence || observed_sequence <= sequence {
        return Err(
            "captured frame does not match the first live countdown after the ownership check"
                .into(),
        );
    }
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("capture directory missing")?;
    let directory = Path::new(&root);
    let session = u128::from_be_bytes(*client.join_snapshot().game_session_id.as_bytes());
    let expected = format!(
        "session={session:032x}\nnext_command_id={next_command}\nprior_server_sequence={sequence}\nserver_sequence={}\nsnapshot_sha256={}\nframe_sha256={}\n",
        envelope.server_sequence(),
        sha256_text(snapshot),
        sha256_text(frame),
    );
    write_new(&directory.join("w05a-snapshot.bin"), snapshot)?;
    write_new(&directory.join("w05a-countdown.bin"), frame)?;
    write_new(&directory.join("w05a-expected.txt"), expected.as_bytes())?;
    Ok(expected.replace('\n', ";"))
}

fn write_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    std::fs::File::create_new(path)?.write_all(bytes)
}
