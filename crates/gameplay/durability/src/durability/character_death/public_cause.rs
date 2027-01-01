//! PUBPROJ stable historical killer identity. Native identity is captured at the
//! lethal owner write, then copied by the fenced receipt transaction. Display
//! names never become join keys (Game public projections V2, owner 2026-11-07).
use super::super::pvp_death_request::{PvpContributorKind, PvpDeathContributor};
use super::*;

/// Fixed-size native provenance keeps the runtime death receipt Copy and bounded.
/// A GameSessionId is private provenance only; its persisted CharacterId is what
/// is captured. Unknown/environment sources remain None, never guessed creatures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(
    clippy::large_enum_variant,
    reason = "bounded Copy provenance retained in existing native lethal work; no allocation at the HP owner"
)]
pub enum PublicDeathCause {
    /// Known native provenance which the accepted public schema cannot encode.
    /// Its digest remains part of occurrence identity; publication fails closed.
    Unpublishable {
        source_digest: [u8; 32],
        creature_key: [u8; 255],
        key_len: u8,
    },
    Player {
        character_id: [u8; 16],
    },
    PlayerSession {
        game_session_id: [u8; 16],
    },
    /// The hit owner proves a creature source kind, even after its identity is gone.
    UnidentifiedCreature,
    Creature {
        key: [u8; 128],
        key_len: u8,
        name: [u8; 64],
        name_len: u8,
    },
}
impl PublicDeathCause {
    pub fn native_creature(key: &str, name: &str) -> Self {
        Self::creature(key, name).unwrap_or_else(|| {
            let mut hash = Sha256::new();
            hash.update(b"oteryn:unpublishable-native-death-cause:v1");
            hash.update((key.len() as u64).to_be_bytes());
            hash.update(key.as_bytes());
            hash.update((name.len() as u64).to_be_bytes());
            hash.update(name.as_bytes());
            Self::unpublishable(hash.finalize().into(), Some(key))
        })
    }
    pub fn creature(key: &str, name: &str) -> Option<Self> {
        if matches!(key, "player" | "unknown")
            || key.is_empty()
            || key.len() > 128
            || !key
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._:-".contains(&b))
            || !crate::native_admission_source::public_projections::projection_name_valid(name)
        {
            return None;
        }
        let mut stored_key = [0; 128];
        let mut stored_name = [0; 64];
        stored_key[..key.len()].copy_from_slice(key.as_bytes());
        stored_name[..name.len()].copy_from_slice(name.as_bytes());
        Some(Self::Creature {
            key: stored_key,
            key_len: u8::try_from(key.len()).ok()?,
            name: stored_name,
            name_len: u8::try_from(name.len()).ok()?,
        })
    }
    fn unpublishable(source_digest: [u8; 32], key: Option<&str>) -> Self {
        let mut creature_key = [0; 255];
        let mut key_len = 0;
        if let Some(key) = key.filter(|key| {
            !matches!(*key, "player" | "unknown")
                && !key.is_empty()
                && key.len() <= 255
                && key
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b":._/-".contains(&b))
        }) {
            creature_key[..key.len()].copy_from_slice(key.as_bytes());
            key_len = key.len() as u8;
        }
        Self::Unpublishable {
            source_digest,
            creature_key,
            key_len,
        }
    }
    fn unpublishable_key(&self) -> Option<&str> {
        let Self::Unpublishable {
            creature_key,
            key_len,
            ..
        } = self
        else {
            return None;
        };
        if *key_len == 0 {
            return None;
        }
        let (key, tail) = creature_key.split_at_checked(usize::from(*key_len))?;
        if tail.iter().any(|b| *b != 0) {
            return None;
        }
        std::str::from_utf8(key).ok()
    }
    /// ADMINAN reads this private dimension with receipt World/time facts.
    /// Invalid known native sources stay quarantined, never relabelled unknown.
    pub fn killer_key(&self) -> Option<&str> {
        match self {
            Self::Player { .. } | Self::PlayerSession { .. } => Some("player"),
            Self::Creature { .. } => self.creature_parts().map(|(key, _)| key),
            Self::UnidentifiedCreature => Some("unknown"),
            Self::Unpublishable { .. } => self.unpublishable_key(),
        }
    }
    pub fn historical_source(
        &self,
    ) -> Option<oteryn_gameplay_foundation::foundation::condition::ConditionHistoricalSource> {
        use oteryn_gameplay_foundation::foundation::condition::ConditionHistoricalSource as H;
        match self {
            Self::Player { .. } | Self::UnidentifiedCreature => None,
            Self::PlayerSession { game_session_id } => Some(H::PlayerSession {
                game_session_id: *game_session_id,
            }),
            Self::Creature { .. } => self.creature_parts().map(|(key, name)| H::Creature {
                key: key.into(),
                name: name.into(),
            }),
            Self::Unpublishable { source_digest, .. } => Some(H::Unpublishable {
                source_digest: *source_digest,
                creature_key: self.unpublishable_key().map(str::to_owned),
            }),
        }
    }
    pub fn from_historical_source(
        source: &oteryn_gameplay_foundation::foundation::condition::ConditionHistoricalSource,
    ) -> Self {
        use oteryn_gameplay_foundation::foundation::condition::ConditionHistoricalSource as H;
        match source {
            H::PlayerSession { game_session_id } => Self::PlayerSession {
                game_session_id: *game_session_id,
            },
            H::Creature { key, name } => Self::native_creature(key, name),
            H::Unpublishable {
                source_digest,
                creature_key,
            } => Self::unpublishable(*source_digest, creature_key.as_deref()),
        }
    }
    /// Use frozen attribution when available and otherwise retain the source kind
    /// the condition owner already proved.
    pub fn from_condition<S>(
        provenance: &oteryn_gameplay_foundation::foundation::condition::ConditionProvenance<S>,
    ) -> Option<Self> {
        use oteryn_gameplay_foundation::foundation::condition::ConditionSourceKind;
        provenance
            .historical_source
            .as_ref()
            .map(Self::from_historical_source)
            .or((provenance.source_kind == ConditionSourceKind::Creature)
                .then_some(Self::UnidentifiedCreature))
    }

    fn creature_parts(&self) -> Option<(&str, &str)> {
        let Self::Creature {
            key,
            key_len,
            name,
            name_len,
        } = self
        else {
            return None;
        };
        let (key, tail) = key.split_at_checked(usize::from(*key_len))?;
        let (name, name_tail) = name.split_at_checked(usize::from(*name_len))?;
        if tail.iter().chain(name_tail).any(|b| *b != 0) {
            return None;
        }
        Some((
            std::str::from_utf8(key).ok()?,
            std::str::from_utf8(name).ok()?,
        ))
    }
    pub(super) fn bind(&self, semantic: &mut Vec<u8>) -> Result<()> {
        semantic.extend_from_slice(b"oteryn:death-public-cause:v1");
        match self {
            Self::Unpublishable { source_digest, .. } => {
                if Self::unpublishable(*source_digest, self.unpublishable_key()) != *self {
                    return Err(CharacterProgressionError::InvalidInput);
                }
                semantic.push(4);
                semantic.extend_from_slice(source_digest);
                push_bytes(semantic, self.unpublishable_key().unwrap_or("").as_bytes())?;
            }
            Self::Player { character_id } => {
                CharacterId::from_bytes(*character_id)
                    .map_err(|_| CharacterProgressionError::InvalidInput)?;
                semantic.push(1);
                semantic.extend_from_slice(character_id);
            }
            Self::PlayerSession { game_session_id } => {
                crate::foundation::GameSessionId::decode(game_session_id)
                    .map_err(|_| CharacterProgressionError::InvalidInput)?;
                semantic.push(2);
                semantic.extend_from_slice(game_session_id);
            }
            Self::UnidentifiedCreature => semantic.push(5),
            Self::Creature { .. } => {
                let (key, name) = self
                    .creature_parts()
                    .ok_or(CharacterProgressionError::InvalidInput)?;
                if Self::creature(key, name).as_ref() != Some(self) {
                    return Err(CharacterProgressionError::InvalidInput);
                }
                semantic.push(3);
                push_bytes(semantic, key.as_bytes())?;
                push_bytes(semantic, name.as_bytes())?;
            }
        }
        Ok(())
    }
}

/// The player cohort in capture order (rank, frozen name, Character) and the player who
/// dealt the most recorded damage, if any harm receipt names one.
pub(super) struct PreparedPlayers {
    players: Vec<(u8, String, CharacterId)>,
    most_damage: Option<CharacterId>,
    final_player: Option<[u8; 16]>,
    /// The last hit was by another player or a player's summon.
    pub(super) final_blow_by_player: bool,
    /// Recorded damage of the cohort in the five-minute window.
    pub(super) damage: u64,
}

impl PreparedPlayers {
    pub(super) fn frag_owners(&self) -> [Option<[u8; 16]>; 2] {
        [self.final_player, self.most_damage.map(|id| *id.as_bytes())]
    }
}

pub(super) async fn prepare_names(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    victim: CharacterId,
    contributors: &[PvpDeathContributor],
    cause: Option<PublicDeathCause>,
) -> std::result::Result<PreparedPlayers, DurabilityError> {
    let final_player = match cause {
        Some(PublicDeathCause::Player { character_id }) => Some(character_id),
        Some(PublicDeathCause::PlayerSession { game_session_id }) => {
            let id: Option<String> = sqlx::query_scalar("SELECT character_id::text FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid")
                .bind(game_session_id.as_slice()).fetch_optional(&mut **tx).await?;
            id.map(|id| uuid_text(&id).map_err(|_| DurabilityError::InvalidStoredState))
                .transpose()?
        }
        _ => None,
    };
    let mut players = Vec::with_capacity(contributors.len());
    let mut cohort = contributors.to_vec();
    cohort.sort_by_key(|c| *c.character_id.as_bytes());
    for contributor in &cohort {
        // Lock names before the first root/progression mutation can take a
        // public head. Shared root locks persist until the death transaction ends;
        // they are historical-name stability, never combat authority.
        let name: String = sqlx::query_scalar(
            "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid FOR SHARE",
        )
        .bind(contributor.character_id.as_bytes().as_slice())
        .fetch_one(&mut **tx)
        .await?;
        players.push((
            if final_player.as_ref() == Some(contributor.character_id.as_bytes()) {
                0
            } else {
                match contributor.kind {
                    PvpContributorKind::Damage => 1,
                    PvpContributorKind::Assist => 2,
                }
            },
            name,
            contributor.character_id,
        ));
    }
    players.sort_by(|a, b| {
        (a.0, a.1.as_bytes(), a.2.as_bytes()).cmp(&(b.0, b.1.as_bytes(), b.2.as_bytes()))
    });
    let (most_damage, damage) = most_damage_player(tx, victim, &players).await?;
    Ok(PreparedPlayers {
        players,
        most_damage,
        final_player,
        final_blow_by_player: matches!(
            cause,
            Some(PublicDeathCause::Player { .. } | PublicDeathCause::PlayerSession { .. })
        ) && final_player.as_ref() != Some(victim.as_bytes()),
        damage,
    })
}

/// Crystal `Player::death` (`mostDamageCreature`): the attacker with the largest damage
/// total. Only player damage has durable amounts (`game_character_pvp_harm`, the same
/// five-minute window as the live contributors), so this is the cohort player with the
/// largest total; a tie keeps the earlier capture position. The second value is the sum of all
/// totals.
async fn most_damage_player(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    victim: CharacterId,
    players: &[(u8, String, CharacterId)],
) -> std::result::Result<(Option<CharacterId>, u64), DurabilityError> {
    if players.is_empty() {
        return Ok((None, 0));
    }
    let cohort: Vec<Vec<u8>> = players
        .iter()
        .map(|(_, _, character)| character.as_bytes().to_vec())
        .collect();
    let rows = sqlx::query("SELECT h.attacker::text AS attacker,sum(h.damage)::bigint AS total FROM game_character_pvp_harm h \
        WHERE h.victim=encode($1,'hex')::uuid AND h.damage>0 AND h.created_at>=clock_timestamp()-interval '5 minutes' \
          AND h.created_at >= COALESCE((SELECT timestamptz 'epoch' + d.committed_at * interval '1 millisecond' \
             FROM game_character_death_receipts d WHERE d.character_id=h.victim \
             ORDER BY d.committed_character_revision DESC LIMIT 1), '-infinity'::timestamptz) \
          AND h.attacker IN (SELECT encode(c,'hex')::uuid FROM unnest($2::bytea[]) c) GROUP BY h.attacker LIMIT 81")
        .bind(victim.as_bytes().as_slice())
        .bind(&cohort)
        .fetch_all(&mut **tx)
        .await?;
    let mut totals = Vec::with_capacity(rows.len());
    for row in rows {
        let attacker: String = row.try_get("attacker")?;
        let total: i64 = row.try_get("total")?;
        let attacker = CharacterId::from_bytes(
            uuid_text(&attacker).map_err(|_| DurabilityError::InvalidStoredState)?,
        )
        .map_err(|_| DurabilityError::InvalidStoredState)?;
        totals.push((attacker, total));
    }
    let damage = totals.iter().fold(0_u64, |sum, (_, total)| {
        sum.saturating_add(total.unsigned_abs())
    });
    let mut best: Option<(CharacterId, i64)> = None;
    for (_, _, character) in players {
        let Some(&(_, total)) = totals.iter().find(|(attacker, _)| attacker == character) else {
            continue;
        };
        if best.is_none_or(|(_, top)| total > top) {
            best = Some((*character, total));
        }
    }
    Ok((best.map(|(character, _)| character), damage))
}

pub(super) async fn capture(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    occurrence: PlayerDeathOccurrence,
    pvp: bool,
    cause: Option<PublicDeathCause>,
    players: PreparedPlayers,
) -> std::result::Result<(), DurabilityError> {
    let mut ordinal: i16 = 0;
    // Without player damage amounts the final blow, when captured at ordinal 0, is the only
    // known damage dealer (a creature, or the final player ranked first).
    let mut most_damage = match (&cause, players.players.first()) {
        (Some(PublicDeathCause::Creature { .. }), _) | (_, Some((0, _, _))) => Some(0),
        _ => None,
    };
    // A native creature final blow is independent of any earlier player damage.
    if let Some(cause @ PublicDeathCause::Creature { .. }) = cause {
        let (key, name) = cause
            .creature_parts()
            .ok_or(DurabilityError::InvalidStoredState)?;
        sqlx::query("INSERT INTO game_public_death_killers(death_occurrence_id,ordinal,kind,creature_key,name) VALUES(encode($1,'hex')::uuid,$2,'creature',$3,$4)")
            .bind(occurrence.as_bytes().as_slice()).bind(ordinal).bind(key).bind(name).execute(&mut **tx).await?;
        ordinal += 1;
    }
    use oteryn_protocol_oteryn::death_protection::FinalBlowKind;
    let final_blow_kind = match cause {
        None => FinalBlowKind::Environment,
        Some(
            PublicDeathCause::Creature { .. }
            | PublicDeathCause::Unpublishable { .. }
            | PublicDeathCause::UnidentifiedCreature,
        ) => FinalBlowKind::Creature,
        Some(PublicDeathCause::Player { .. } | PublicDeathCause::PlayerSession { .. }) => {
            FinalBlowKind::Player
        }
    };
    if final_blow_kind == FinalBlowKind::Player {
        capture_player_kill_credits(tx, occurrence, &players).await?;
    }
    for (_, name, character) in players.players {
        if players.most_damage == Some(character) {
            most_damage = Some(ordinal);
        }
        sqlx::query("INSERT INTO game_public_death_killers(death_occurrence_id,ordinal,kind,character_id,name) VALUES(encode($1,'hex')::uuid,$2,'player',encode($3,'hex')::uuid,$4)")
            .bind(occurrence.as_bytes().as_slice()).bind(ordinal).bind(character.as_bytes().as_slice()).bind(name).execute(&mut **tx).await?;
        ordinal += 1;
    }
    sqlx::query("INSERT INTO game_public_death_classifications(death_occurrence_id,pvp,publishable,killer_key,most_damage_ordinal,final_blow_kind) VALUES(encode($1,'hex')::uuid,$2,$3,$4,$5,$6)")
        .bind(occurrence.as_bytes().as_slice()).bind(pvp).bind(!matches!(cause,Some(PublicDeathCause::Unpublishable {..}))).bind(cause.as_ref().map_or(Some("unknown"),PublicDeathCause::killer_key)).bind(most_damage).bind(final_blow_kind as i16).execute(&mut **tx).await?;
    Ok(())
}

/// A justified hit still has the same native final-blow and contribution owners.
async fn capture_player_kill_credits(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    occurrence: PlayerDeathOccurrence,
    players: &PreparedPlayers,
) -> std::result::Result<(), DurabilityError> {
    let Some(final_player) = players.final_player else {
        return Ok(());
    };
    let mut cohort = vec![final_player.to_vec()];
    cohort.extend(
        players
            .players
            .iter()
            .map(|(_, _, character)| character.as_bytes())
            .filter(|character| **character != final_player)
            .map(|character| character.to_vec()),
    );
    // Character ids themselves are retained so stepping away, relogging, a rename,
    // or expiry of the punishment ledger cannot change kill credit.
    sqlx::query(
        "INSERT INTO game_character_player_kill_credits
           (character_id, death_occurrence_id, committed_at, final_blow)
         SELECT r.character_id, d.death_occurrence_id, d.committed_at, c.ordinal=1
         FROM game_character_death_receipts d
         JOIN game_character_roots killer
           ON killer.character_id=encode($2,'hex')::uuid
          AND killer.world_id=d.death_world_id AND killer.character_id<>d.character_id
         CROSS JOIN unnest($3::bytea[]) WITH ORDINALITY AS c(id,ordinal)
         JOIN game_character_roots r ON r.character_id=encode(c.id,'hex')::uuid
          AND r.world_id=d.death_world_id AND r.character_id<>d.character_id
         WHERE d.death_occurrence_id=encode($1,'hex')::uuid",
    )
    .bind(occurrence.as_bytes().as_slice())
    .bind(final_player.as_slice())
    .bind(cohort)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "synthetic source identity and semantic binding assertions"
)]
mod tests {
    use super::*;
    #[test]
    fn native_creature_cause_preserves_identity_and_historical_display() {
        let cause = PublicDeathCause::creature("oteryn:creature.dragon", "Dragon").unwrap();
        assert_eq!(
            cause.creature_parts(),
            Some(("oteryn:creature.dragon", "Dragon"))
        );
        assert!(PublicDeathCause::creature("Dragon", "Dragon").is_none());
        for reserved in ["player", "unknown"] {
            assert!(PublicDeathCause::creature(reserved, "Dragon").is_none());
            let native = PublicDeathCause::native_creature(reserved, "Dragon");
            assert!(matches!(native, PublicDeathCause::Unpublishable { .. }));
            assert_eq!(
                native.killer_key(),
                None,
                "reserved creature keys quarantine rather than alias a valid analytics bucket"
            );
        }
        assert_eq!(
            PublicDeathCause::Player {
                character_id: [0; 16]
            }
            .killer_key(),
            Some("player")
        );
        let long_key = format!("oteryn:creature.{}", "a".repeat(150));
        let native = PublicDeathCause::native_creature(&long_key, "Dragon");
        assert!(matches!(native, PublicDeathCause::Unpublishable { .. }));
        assert_eq!(
            native.killer_key(),
            Some(long_key.as_str()),
            "valid native identity survives a narrower public bound"
        );
        let retained = native.historical_source().unwrap();
        assert_eq!(PublicDeathCause::from_historical_source(&retained), native);

        let unknown = PublicDeathCause::native_creature("Dragon", "Dragon");
        assert!(matches!(unknown, PublicDeathCause::Unpublishable { .. }));
        let mut unknown_binding = Vec::new();
        unknown.bind(&mut unknown_binding).unwrap();
        let mut different_unknown = Vec::new();
        PublicDeathCause::native_creature("Other", "Dragon")
            .bind(&mut different_unknown)
            .unwrap();
        assert_ne!(unknown_binding, different_unknown);

        assert!(PublicDeathCause::creature("oteryn:creature.dragon", "Bad\\Name").is_none());
        let mut before = Vec::new();
        cause.bind(&mut before).unwrap();
        let mut renamed = Vec::new();
        PublicDeathCause::creature("oteryn:creature.dragon", "Old Dragon")
            .unwrap()
            .bind(&mut renamed)
            .unwrap();
        assert_ne!(before, renamed, "replayed source changes must conflict");
        let mut different = Vec::new();
        PublicDeathCause::creature("oteryn:creature.dragon_lord", "Dragon")
            .unwrap()
            .bind(&mut different)
            .unwrap();
        assert_ne!(
            before, different,
            "historical name cannot replace content identity"
        );
    }
}
