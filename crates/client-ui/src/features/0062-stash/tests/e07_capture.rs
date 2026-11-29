use oteryn_client_runtime::{
    cui3::item_view,
    depot::Items,
    stash::{CommandStatus, StashResponse, stash},
};
use sha2::{Digest, Sha256};
pub(super) type Error = Box<dyn std::error::Error>;

pub(super) struct Capture {
    pub(super) items: Items,
    pub(super) after_stow: Items,
    pub(super) after_withdraw: Items,
    pub(super) relog_items: Items,
    pub(super) open: Vec<u8>,
    pub(super) stow: Vec<u8>,
    pub(super) browse: Vec<u8>,
    pub(super) withdraw: Vec<u8>,
    pub(super) after: Vec<u8>,
    pub(super) relog: Vec<u8>,
    pub(super) expected: String,
}

pub(super) fn capture_digest(files: &[Vec<u8>]) -> String {
    let mut digest = Sha256::new();
    for bytes in files {
        digest.update((bytes.len() as u64).to_be_bytes());
        digest.update(bytes);
    }
    digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(super) fn check_binding(binding: &str, metadata: &str, files: &[Vec<u8>]) -> Result<(), Error> {
    let session = value(metadata, "session")?;
    let sequences = value(metadata, "sequences")?;
    let commands = value(metadata, "commands")?;
    let relog = value(metadata, "relog")?;
    if binding
        != format!(
            "session={session} sequences={sequences} commands={commands} relog={relog} digest={}",
            capture_digest(files)
        )
    {
        return Err("E07 capture digest or run identity mismatch".into());
    }
    for chain in [commands, sequences] {
        let values = chain
            .split(',')
            .map(str::parse::<u64>)
            .collect::<Result<Vec<_>, _>>()?;
        if values.len() != 5 || values[0] == 0 || !values.windows(2).all(|pair| pair[0] < pair[1]) {
            return Err("E07 invalid command or server sequence chain".into());
        }
    }
    let mut relog = relog.split(':');
    let relog_session = relog.next().ok_or("E07 missing relog session")?;
    let relog_command = relog
        .next()
        .ok_or("E07 missing relog command")?
        .parse::<u64>()?;
    let relog_sequence = relog
        .next()
        .ok_or("E07 missing relog sequence")?
        .parse::<u64>()?;
    if relog_session.is_empty()
        || relog_session == session
        || relog_command == 0
        || relog_sequence == 0
        || relog.next().is_some()
    {
        return Err("E07 invalid relog identity or sequence".into());
    }
    Ok(())
}

pub(super) fn capture() -> Result<Capture, Error> {
    let root =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("E07 live capture directory absent")?;
    let root = std::path::Path::new(&root);
    let files = [
        "e07-inventory.bin",
        "e07-carried-views.bin",
        "e07-stow-inventory.bin",
        "e07-stow-views.bin",
        "e07-withdraw-inventory.bin",
        "e07-withdraw-views.bin",
        "e07-open.bin",
        "e07-stow.bin",
        "e07-browse.bin",
        "e07-withdraw.bin",
        "e07-after.bin",
        "e07-expected.txt",
        "e07-relog.bin",
        "e07-relog-inventory.bin",
        "e07-relog-views.bin",
    ]
    .map(|name| std::fs::read(root.join(name)))
    .into_iter()
    .collect::<Result<Vec<_>, _>>()?;
    let expected = std::str::from_utf8(&files[11])?;
    check_binding(
        &std::env::var("NODE_BOOT_E07_CAPTURE_BINDING")?,
        expected,
        &files,
    )?;
    let decode = |bytes| {
        item_view::decode_character_inventory_with_appearances(bytes, true, true)
            .map_err(|error| format!("inventory capture: {error:?}"))
    };
    let items = |index: usize| -> Result<Items, Error> {
        let containers =
            oteryn_client_runtime::depot::container_tree::decode_container_views_with_appearances(
                &files[index + 1],
                true,
                true,
                true,
            )
            .map_err(|error| format!("container views capture: {error:?}"))?;
        if !containers.views.is_empty() {
            return Err("E07 had unexpected open container views".into());
        }
        Ok(Items {
            inventory: decode(files[index].as_slice())?,
            containers_selected: true,
            ..Default::default()
        })
    };
    Ok(Capture {
        items: items(0)?,
        after_stow: items(2)?,
        after_withdraw: items(4)?,
        relog_items: items(13)?,
        open: files[6].clone(),
        stow: files[7].clone(),
        browse: files[8].clone(),
        withdraw: files[9].clone(),
        after: files[10].clone(),
        relog: files[12].clone(),
        expected: expected.to_owned(),
    })
}

pub(super) fn value<'a>(expected: &'a str, key: &str) -> Result<&'a str, Error> {
    expected
        .lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
        .ok_or_else(|| format!("expected.txt lacks {key}").into())
}

pub(super) fn response(payload: &[u8]) -> Result<StashResponse, Error> {
    Ok(StashResponse {
        status: CommandStatus::Accepted,
        reply: stash::decode_stash_reply(payload).map_err(|error| format!("{error:?}"))?,
    })
}
