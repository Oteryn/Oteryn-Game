use super::*;
use oteryn_admin_contracts::HostId;
use oteryn_gameplay_node_files::secure_file::{FileClass, effective_uid, read_checked};
use serde::Deserialize;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use std::path::PathBuf;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MigrationRoute {
    pub(crate) database_id: String,
    pub(crate) credential_file: PathBuf,
}

impl MigrationRoute {
    pub(crate) fn is_valid(&self) -> bool {
        self.credential_file.is_absolute() && HostId::try_from(self.database_id.clone()).is_ok()
    }

    pub(crate) fn check_database(options: &PgConnectOptions) -> Result<(), E> {
        match options.get_database() {
            Some(database) if !database.is_empty() => Ok(()),
            _ => Err(E::AdmInvalidParams),
        }
    }

    // Only the credentials change. The ordinary agent connection pins the
    // server, TLS settings and database, so credential rotation cannot retarget.
    pub(super) fn owner_pool(&self, agent: &PgPool) -> Result<PgPool, E> {
        let pinned = agent.connect_options();
        Self::check_database(&pinned)?;
        let bytes = read_checked(
            &self.credential_file,
            FileClass::Secret,
            effective_uid(),
            4096,
        )
        .map_err(|_| E::AdmTargetUnavailable)?;
        let value = oteryn_admin_contracts::parse_json(&bytes).map_err(|_| E::AdmForbidden)?;
        let credential: Credential = serde_json::from_value(value).map_err(|_| E::AdmForbidden)?;
        if credential.password.is_empty()
            || credential.username.is_empty()
            || credential.username == pinned.get_username()
        {
            return Err(E::AdmForbidden);
        }
        let options = (*pinned)
            .clone()
            .username(&credential.username)
            .password(&credential.password);
        Ok(PgPoolOptions::new()
            .max_connections(1)
            .acquire_timeout(DATABASE_REPLY_BUDGET)
            .connect_lazy_with(options))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Credential {
    username: String,
    password: String,
}

pub(super) async fn verify_owner(connection: &mut PgConnection) -> Result<String, E> {
    sqlx::query_scalar(
        "SELECT rolvaliduntil::text FROM pg_catalog.pg_roles
         WHERE rolname = session_user AND rolname = current_user AND rolcanlogin
           AND NOT rolsuper AND NOT rolcreaterole AND NOT rolcreatedb
           AND NOT rolreplication AND NOT rolbypassrls
           AND rolvaliduntil > clock_timestamp()
           AND rolvaliduntil <= clock_timestamp() + interval '30 minutes'",
    )
    .fetch_optional(connection)
    .await
    .map_err(|_| E::AdmTargetUnavailable)?
    .ok_or(E::AdmForbidden)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn migration_owner_cannot_connect_using_its_username_as_database() {
        let route = MigrationRoute {
            database_id: "game".into(),
            credential_file: PathBuf::new(),
        };
        let options = PgConnectOptions::new_without_environment().username("ordinary-agent");
        let implicit = PgPoolOptions::new().connect_lazy_with(options.clone());
        // Reject the implicit database before reading any migration credentials.
        assert!(matches!(
            route.owner_pool(&implicit),
            Err(E::AdmInvalidParams)
        ));
        assert_eq!(
            MigrationRoute::check_database(&options.database("game-db")),
            Ok(())
        );
    }
}
