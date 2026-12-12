use super::{
    DETECTORS, PARITY_DIR, exception, formulas, refusal, require_live, shrink_only, sql, ui,
    validate_inventory,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[test]
fn qualification_uses_the_approved_allowlist_inventory() -> Result<(), String> {
    validate_inventory()?;
    let root = super::workspace_root()?;
    for detector in DETECTORS {
        super::allowlist(&root, detector)?;
    }
    Ok(())
}

#[test]
fn qualification_allowlist_rejects_additions_and_requires_vanishing_entries_to_be_removed()
-> Result<(), String> {
    let record = "sample-01 sample-lane fixture.rs:2 Pending";
    let behaviour = "The operation reports its final outcome.";
    let entry = exception(record)?;
    let approved = BTreeSet::from([entry]);
    let allowed = shrink_only(&format!("{record} | {behaviour}"), &approved)?;
    let observed = BTreeSet::from([exception(record)?.site]);
    require_live(&observed, &allowed)?;

    let added = shrink_only(
        &format!(
            "{record} | {behaviour}\nsample-02 sample-lane fixture.rs:3 Pending | {behaviour}"
        ),
        &approved,
    );
    assert!(
        matches!(added, Err(error) if error.contains("outside the approved inventory") && error.contains("fixture.rs:3"))
    );
    let vanished = require_live(&BTreeSet::new(), &allowed);
    assert!(
        matches!(vanished, Err(error) if error.contains("sample-01") && error.contains("fixture.rs:2"))
    );
    require_live(&BTreeSet::new(), &shrink_only("", &approved)?)
}

struct Checkout(PathBuf);

impl Checkout {
    fn create() -> Result<Self, Box<dyn std::error::Error>> {
        let directory = std::env::temp_dir().join(format!(
            "oteryn-qualification-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos(),
        ));
        fs::create_dir(&directory)?;
        let checkout = Self(directory);
        let result = Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(&checkout.0)
            .output()?;
        if !result.status.success() {
            return Err(String::from_utf8_lossy(&result.stderr).into_owned().into());
        }
        Ok(checkout)
    }

    fn write(
        &self,
        path: impl AsRef<Path>,
        source: &str,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let path = self.0.join(path);
        fs::create_dir_all(
            path.parent()
                .ok_or("qualification fixture requires a parent")?,
        )?;
        fs::write(path, source)?;
        Ok(())
    }
}

impl Drop for Checkout {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn qualification_detectors_follow_behavior_in_new_sources() -> Result<(), Box<dyn std::error::Error>>
{
    let paths = Checkout::create()?;
    for detector in DETECTORS {
        paths.write(format!("{PARITY_DIR}/{detector}.allowlist"), "")?;
    }
    paths.write(format!("{PARITY_DIR}/registry.toml"), "")?;
    let migration = "apps/example/migrations/0001_catalogue.sql";
    paths.write(
        migration,
        "CREATE TABLE demo_rows(id int); INSERT INTO demo_rows VALUES(1);",
    )?;
    paths.write(
        "apps/example/src/reader.rs",
        r#"
fn read() { sqlx::query_as!(Row, "SELECT id FROM demo_rows"); }
#[cfg(test)] mod tests {
    fn fixture() { sqlx::query!("INSERT INTO demo_rows VALUES (2)"); }
}
"#,
    )?;
    let root = &paths.0;
    let missing_writer = sql::validate(root);
    assert!(
        matches!(missing_writer, Err(error) if error.contains("apps/example/src/reader.rs:2 demo_rows"))
    );
    paths.write(
        migration,
        r#"
CREATE TABLE demo_rows(id int);
CREATE FUNCTION demo_writer() RETURNS trigger LANGUAGE plpgsql AS $writer$
BEGIN
    INSERT INTO demo_rows VALUES(NEW.id);
    RETURN NEW;
END $writer$;
CREATE FUNCTION demo_fee() RETURNS trigger LANGUAGE plpgsql AS $guard$
BEGIN
    IF NEW.fee <> NEW.amount * 2 THEN
        RAISE EXCEPTION 'Fee must agree with the recorded amount';
    END IF;
    RETURN NEW;
END $guard$;
"#,
    )?;
    sql::validate(root)?;
    assert!(matches!(formulas::validate(root), Err(error) if error.contains("demo_fee")));
    paths.write(
        "apps/example/src/fees.rs",
        r#"
fn fee(amount: u32) -> u32 { amount * 2 }
#[test]
fn recorded_fee_agrees() { assert_eq!(fee(2), 4); }
"#,
    )?;
    let registry = format!("{PARITY_DIR}/registry.toml");
    let entry = format!(
        r#"
[[formula]]
migration = "{migration}"
sql = "demo_fee"
rust = "apps/example/src/fees.rs::fee"
parity = "apps/example/src/fees.rs::recorded_fee_agrees"
"#
    );
    paths.write(&registry, &entry)?;
    formulas::validate(root)?;
    paths.write(
        &registry,
        &entry.replace("recorded_fee_agrees", "absent_parity_test"),
    )?;
    assert!(
        matches!(formulas::validate(root), Err(error) if error.contains("cannot resolve") && error.contains("absent_parity_test"))
    );

    let panel = "apps/client/src/bevy_shell/game_ui/panel.rs";
    let update = r#"
fn update(mut commands: Commands, row: Entity) {
    commands.entity(row).despawn();
    let mut deferred = commands.entity(row);
    deferred.insert(Label);
}
"#;
    paths.write(panel, update)?;
    assert!(
        matches!(ui::validate(root), Err(error) if error.contains("panel.rs:5 EntityCommands::insert"))
    );
    paths.write(
        panel,
        &update.replace("deferred.insert", "deferred.try_insert"),
    )?;
    ui::validate(root)?;

    let handler = "crates/gameplay/dispatch/src/gameplay_transport/command.rs";
    let outcome = r#"
enum CommandOutcome { Applied, Rejected }
fn handle(input: PlayerCommand) -> Result<CommandOutcome, CommandError> {
    Err(CommandError::WrongState)
}
"#;
    paths.write(handler, outcome)?;
    assert!(
        matches!(refusal::validate(root), Err(error) if error.contains("command.rs:4 WrongState"))
    );
    paths.write(
        handler,
        &outcome.replace(
            "Err(CommandError::WrongState)",
            "Ok(CommandOutcome::Rejected)",
        ),
    )?;
    refusal::validate(root)?;
    let outcome = r#"
enum CommandOutcome { Applied, Rejected }
fn handle(input: PlayerCommand) -> Result<CommandOutcome, ()> {
    if input.is_full() {
        return Err(());
    }
    Ok(CommandOutcome::Applied)
}
"#;
    paths.write(handler, outcome)?;
    assert!(
        matches!(refusal::validate(root), Err(error) if error.contains("command.rs:5 UnitRefusal"))
    );
    paths.write(
        handler,
        &outcome.replace("Err(())", "Ok(CommandOutcome::Rejected)"),
    )?;
    refusal::validate(root)?;
    Ok(())
}
