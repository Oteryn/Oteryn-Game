//! W21 boss difficulty qualification and native replay capture.
use super::*;

#[path = "w21_difficulty_proof.rs"]
mod difficulty_proof;

const START_REFUSAL: &str =
    "source:crates/gameplay/durability/src/durability/boss_difficulty.rs:222";

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(90), difficulty_proof::journey(clients)).await;
    let detail = match result {
        Ok(Ok(boss)) => {
            let error = verdict::HarnessError::boxed(
                verdict::Cause::Precondition {
                    name: "accepted-boss-difficulty-profile".into(),
                },
                format!(
                    "step=start;observed=NoAcceptedProfile;{START_REFUSAL};needed=accepted-profile-for-{boss}"
                ),
            );
            verdict::record_error(error.as_ref());
            error.to_string()
        }
        Ok(Err(error)) => compact(&error.to_string()),
        Err(_) => "step=journey-observed=timeout".to_owned(),
    };
    evidence(&format!(
        "e2e_all scenario=W21.full status=FAIL seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn compact(value: &str) -> String {
    let token: String = value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
        .chars()
        .take(300)
        .collect();
    if token.is_empty() {
        "unknown".to_owned()
    } else {
        token
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_refusal_cites_the_durable_owner_line() {
        assert!(START_REFUSAL.starts_with("source:crates/gameplay/durability/"));
        assert!(!START_REFUSAL.contains(char::is_whitespace));
    }

    #[test]
    fn compact_is_one_token() {
        assert!(!compact("a b\nc").contains(char::is_whitespace));
    }
}
