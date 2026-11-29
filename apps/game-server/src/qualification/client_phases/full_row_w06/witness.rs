use super::{TestResult, evidence, required};
use std::{
    fs::{File, read_dir},
    io::{BufRead, BufReader, Seek, SeekFrom},
};

pub(super) struct LogWindow(File);

impl LogWindow {
    pub(super) fn open() -> TestResult<Self> {
        let mut log = None;
        for entry in read_dir(required("OTERYN_W06_NODE_LOG_ROOT")?)? {
            let entry = entry?;
            if entry.file_type()?.is_dir()
                && entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("node-boot.")
            {
                if log.is_some() {
                    return Err("W06 requires exactly one dedicated node log".into());
                }
                log = Some(File::open(entry.path().join("node.log"))?);
            }
        }
        let mut log = log.ok_or("W06 dedicated node log missing")?;
        log.seek(SeekFrom::End(0))?;
        Ok(Self(log))
    }

    pub(super) fn report(self, require_spent: bool) -> TestResult {
        report(BufReader::new(self.0), require_spent, evidence)
    }
}

fn report(log: impl BufRead, require_spent: bool, mut emit: impl FnMut(&str)) -> TestResult {
    let mut spent = 0;
    for line in log.lines() {
        let line = line?;
        let mut fields = line.split_whitespace();
        if fields.next() != Some("oteryn-game-server") {
            continue;
        }
        if fields
            .clone()
            .any(|field| field == "event=charm_guard_recovered")
        {
            let reason = ["RootUnavailable", "RootPassDeadlineExceeded"]
                .into_iter()
                .find(|reason| line.contains(reason))
                .unwrap_or("unreported");
            let mut witness =
                format!("W06_READ_WITNESS event=charm_guard_recovered reason={reason}");
            for key in ["ts", "command_id"] {
                if let Some(value) = fields.clone().find_map(|field| {
                    let (name, value) = field.split_once('=')?;
                    (name == key && value.parse::<u64>().is_ok()).then_some(value)
                }) {
                    witness.push_str(&format!(" {key}={value}"));
                }
            }
            emit(&witness);
        } else if fields.any(|field| field == "event=echo_qualification_consumed") {
            spent += 1;
            emit("FIXTURE rng=consumed row=W06 event=echo_qualification_consumed");
        }
    }
    if require_spent && spent != 1 {
        return Err(format!("W06 expected one spent override witness, got {spent}").into());
    }
    Ok(())
}

#[test]
fn w06_log_witnesses_emit_only_allowlisted_fields_and_require_one_spend() -> TestResult {
    let spend = "oteryn-game-server event=echo_qualification_consumed secret=hidden\n";
    let recovered = concat!(
        "oteryn-game-server ts=15 event=charm_guard_recovered ",
        "command_id=38 detail=RootPassDeadlineExceeded secret=hidden\n"
    );
    let log = format!("unrelated event=echo_qualification_consumed\n{spend}{recovered}");
    let mut evidence = Vec::new();
    report(log.as_bytes(), true, |line| evidence.push(line.to_owned()))?;
    assert_eq!(
        evidence,
        [
            "FIXTURE rng=consumed row=W06 event=echo_qualification_consumed",
            "W06_READ_WITNESS event=charm_guard_recovered reason=RootPassDeadlineExceeded ts=15 command_id=38",
        ]
    );
    assert!(report(recovered.as_bytes(), true, |_| {}).is_err());
    assert!(report(spend.repeat(2).as_bytes(), true, |_| {}).is_err());
    Ok(())
}
