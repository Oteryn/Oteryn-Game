use super::*;
use oteryn_admin_contracts::HostId;
use oteryn_gameplay_node_files::secure_file::{FileClass, effective_uid, read_checked};
use serde::Deserialize;
use sqlx::postgres::PgPoolOptions;
use std::path::PathBuf;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MigrationRoute {
    pub(crate) database_id: String,
    pub(crate) credential_file: PathBuf,
}

impl MigrationRoute {
    pub(crate) fn is_valid(&self) -> bool {
        self.credential_file.is_absolute() && HostId::try_from(self.database_id.clone()).is_ok()
    }

    // Only the credentials change. The ordinary agent connection pins the
    // server, TLS settings and database, so credential rotation cannot retarget.
    pub(super) fn owner_pool(&self, agent: &PgPool) -> Result<PgPool, E> {
        let bytes = read_checked(
            &self.credential_file,
            FileClass::Secret,
            effective_uid(),
            4096,
        )
        .map_err(|_| E::AdmTargetUnavailable)?;
        let value = oteryn_admin_contracts::parse_json(&bytes).map_err(|_| E::AdmForbidden)?;
        let credential: Credential = serde_json::from_value(value).map_err(|_| E::AdmForbidden)?;
        let pinned = agent.connect_options();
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
