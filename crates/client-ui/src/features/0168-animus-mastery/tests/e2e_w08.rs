//! Replays the mastery pages the W08 client row captures through the production panel.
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

fn replay(capture: &str) -> TestResult {
    let mut lines = capture.lines();
    let xp_selected = lines.next().ok_or("empty capture")? == "panel 1";
    let mut panel = AnimusPanel {
        selected: true,
        xp_selected,
        open: true,
        ..Default::default()
    };
    let mut replies = 0;
    for line in lines {
        let [op, code, payload, shown] = line.split(' ').collect::<Vec<_>>()[..] else {
            return Err(format!("capture line: {line}").into());
        };
        request(&mut panel, Intent::Refresh).ok_or("panel built no command")?;
        let accepted = matches!(code, "Accepted" | "DuplicateReplay");
        assert_eq!(
            panel.finish(accepted, &unhex(payload)?),
            op != "refused",
            "{op}"
        );
        assert_eq!(panel_text(&panel).into_bytes(), unhex(shown)?, "{op}");
        replies += 1;
    }
    assert!(replies > 0, "the capture holds no reply");
    Ok(())
}

#[test]
fn e2e_w08_replays_the_panel_exchanges() -> TestResult {
    match std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        Some(directory) => replay(&std::fs::read_to_string(
            std::path::Path::new(&directory).join("w08-exchanges.txt"),
        )?),
        None => replay(
            "panel 0\npage Accepted 000000 416e696d7573204d6173746572790d0a436f6d706c6574656420737065636965733a20300d0a4e6f20636f6d706c657465642073706563696573207965742e20436f6d706c657465206120536f756c70697420656e636f756e74657220746f206561726e206d6173746572792e0d0a\nrefused Rejected - 416e696d7573204d6173746572790d0a436f6d706c6574656420737065636965733a20300d0a4e6f20636f6d706c657465642073706563696573207965742e20436f6d706c657465206120536f756c70697420656e636f756e74657220746f206561726e206d6173746572792e0d0a416e696d7573207265717565737420726566757365643b207265667265736820746f2074727920616761696e\n",
        ),
    }
}
