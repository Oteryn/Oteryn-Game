//! Characters of the disposable Open PvP World (`run.sh`, `PVP_ACCOUNT_IDS`).
//! Rows with a player fight or a PvP-only rune run there: the baseline World is no-PvP, so
//! its server refuses the first hit.
use super::*;
use std::collections::BTreeSet;

/// One Character of the Open PvP World and the build it is given before its first row.
#[derive(Clone, Copy)]
pub(super) struct Member {
    account_env: &'static str,
    profile: &'static str,
    level: u32,
    gold: i64,
}

const fn killer(account_env: &'static str) -> Member {
    Member {
        account_env,
        profile: "knight",
        level: 100,
        gold: 0,
    }
}

/// Level 12 keeps the Adventurer death exemption, which ends at level 21 for good.
pub(super) const ADVENTURER: Member = Member {
    account_env: "NODE_BOOT_PVP_ADVENTURER_ACCOUNT",
    profile: "levitate",
    level: 12,
    gold: 10_000,
};
/// An unjustified kill locks its killer in the World for 15 minutes, so every fight to the
/// death has a killer of its own.
pub(super) const KILLER: Member = killer("NODE_BOOT_PVP_KILLER_ACCOUNT");
pub(super) const CONSUMPTION_KILLER: Member = killer("NODE_BOOT_PVP_CONSUMPTION_KILLER_ACCOUNT");
pub(super) const TWIST_KILLER: Member = killer("NODE_BOOT_PVP_TWIST_KILLER_ACCOUNT");
pub(super) const SERVICES_KILLER: Member = killer("NODE_BOOT_PVP_SERVICES_KILLER_ACCOUNT");
/// Level 25 stays above 21 after the row's two deaths, so no death is an Adventurer death.
pub(super) const CONSUMPTION_VICTIM: Member = Member {
    account_env: "NODE_BOOT_PVP_CONSUMPTION_ACCOUNT",
    profile: "death-sorcerer",
    level: 25,
    gold: 20_000,
};
pub(super) const SERVICES_VICTIM: Member = Member {
    account_env: "NODE_BOOT_PVP_SERVICES_ACCOUNT",
    profile: "death-sorcerer",
    level: 25,
    gold: 100_000,
};
pub(super) const RUNE_CASTER: Member = Member {
    account_env: "NODE_BOOT_PVP_CASTER_ACCOUNT",
    profile: "rune-druid",
    level: 100,
    gold: 100_000,
};

pub(super) struct PvpWorld {
    address: SocketAddr,
    url: String,
    accounts: Vec<String>,
    characters: Vec<[u8; 16]>,
    world: [u8; 16],
    channel: [u8; 16],
    scope_generation: u64,
}

impl PvpWorld {
    /// Reads the World's scope and the one Character of each account.
    pub(super) async fn open(accounts: Vec<String>) -> TestResult<Self> {
        let url = required("NODE_BOOT_PVP_DATABASE_URL")?;
        let world = crate::node::uuid_bytes(&required("NODE_BOOT_PVP_WORLD_ID")?)
            .ok_or("invalid NODE_BOOT_PVP_WORLD_ID")?;
        let channel = crate::node::uuid_bytes(&required("NODE_BOOT_PVP_CHANNEL_ID")?)
            .ok_or("invalid NODE_BOOT_PVP_CHANNEL_ID")?;
        // Same bounded, read-only PgConnection pattern as the node-boot fixture read.
        let mut database = sqlx::PgConnection::connect(&url).await?;
        let world_type: i16 = sqlx::query_scalar("SELECT world_type FROM game_spell_field_world_policies WHERE world_id=encode($1,'hex')::uuid AND world_policy_revision='policy-s3b-1'")
            .bind(world.as_slice()).fetch_one(&mut database).await?;
        if world_type != 2 {
            return Err(format!("PvP World policy world_type={world_type};expected=2 (Open PvP);source:tools/qualification/node_boot/stage_scenarios.sh").into());
        }
        let mut characters = Vec::new();
        for account in &accounts {
            let found: Vec<Vec<u8>> = sqlx::query_scalar("SELECT uuid_send(character_id) FROM game_character_roots WHERE account_id=$1::uuid AND world_id=encode($2,'hex')::uuid LIMIT 2")
                .bind(account).bind(world.as_slice()).fetch_all(&mut database).await?;
            let [character] = found.as_slice() else {
                return Err(format!(
                    "PvP World Account must own exactly one Character: account={account} count={}",
                    found.len()
                )
                .into());
            };
            characters.push(<[u8; 16]>::try_from(character.as_slice())?);
        }
        let scope_generation: String = sqlx::query_scalar("SELECT ownership_generation::text FROM game_runtime_scope_assignments WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid AND state=1")
            .bind(world.as_slice()).bind(channel.as_slice()).fetch_one(&mut database).await?;
        database.close().await?;
        Ok(Self {
            address: required("NODE_BOOT_PVP_ADDRESS")?.parse()?,
            url,
            accounts,
            characters,
            world,
            channel,
            scope_generation: scope_generation.parse()?,
        })
    }

    /// Opens the World with these members in slot order, each with its declared build and gold.
    pub(super) async fn prepared(
        scope: &SeamClients<'_>,
        row: &str,
        members: &[Member],
    ) -> TestResult<Self> {
        let accounts = members
            .iter()
            .map(|member| required(member.account_env))
            .collect::<std::io::Result<_>>()?;
        let opened = Self::open(accounts).await?;
        let clients = opened.clients(scope);
        for (index, member) in members.iter().enumerate() {
            if is_prepared(member) {
                wait_character_released(&clients, index).await?;
                continue;
            }
            character_prep::prepare_build(&clients, index, member.level, member.profile)
                .await
                .map_err(|error| format!("{} preparation: {error}", member.account_env))?;
            if member.gold > 0 {
                full_row_e06::deposit_bank_gold(&clients, index, row, member.gold).await?;
            }
            mark_prepared(member);
        }
        Ok(opened)
    }

    pub(super) fn clients<'a>(&'a self, scope: &SeamClients<'a>) -> SeamClients<'a> {
        SeamClients {
            address: self.address,
            accounts: &self.accounts,
            characters: &self.characters,
            world: self.world,
            channel: self.channel,
            scope_generation: self.scope_generation,
            url: &self.url,
            runtime: None,
            ..*scope
        }
    }
}

/// A build is granted once per Character; later rows of the run reuse it.
fn prepared_accounts() -> std::sync::MutexGuard<'static, BTreeSet<&'static str>> {
    static PREPARED: std::sync::Mutex<BTreeSet<&'static str>> =
        std::sync::Mutex::new(BTreeSet::new());
    PREPARED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn is_prepared(member: &Member) -> bool {
    prepared_accounts().contains(member.account_env)
}

fn mark_prepared(member: &Member) {
    prepared_accounts().insert(member.account_env);
}

/// Each node serves one World (`node/config.rs` `ScopeConfig`); the Open PvP World's node has
/// its own root-only control socket (`stage_scenarios.sh` `pvp_world_ready`).
pub(super) fn control_socket(world: [u8; 16]) -> TestResult<String> {
    Ok(required(control_socket_env(world))?)
}

pub(super) fn control_socket_env(world: [u8; 16]) -> &'static str {
    let pvp = std::env::var("NODE_BOOT_PVP_WORLD_ID")
        .ok()
        .and_then(|world| crate::node::uuid_bytes(&world));
    if pvp == Some(world) {
        "NODE_BOOT_PVP_CONTROL_SOCKET"
    } else {
        "NODE_BOOT_CONTROL_SOCKET"
    }
}
