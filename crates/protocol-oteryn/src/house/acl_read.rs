use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HouseAclSelector {
    Guest,
    Subowner,
    Door { x: u16, y: u16, floor: i8 },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HouseAclRead {
    pub house: String,
    pub selector: HouseAclSelector,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HouseAclSnapshot {
    pub revision: u64,
    pub members: Vec<[u8; 16]>,
    /// Aligned display names for a details read. A missing character leaves an empty entry.
    pub member_names: Vec<String>,
    /// Absent on legacy replies. A present empty list means there are no active guild selectors.
    pub guild_selectors: Option<Vec<String>>,
}

pub fn encode_house_acl_read_query(
    world: [u8; 16],
    town: &str,
    read: &HouseAclRead,
) -> Result<Vec<u8>> {
    uuid(&world)?;
    text(read.house.as_bytes())?;
    let mut nested = Vec::new();
    bytes(&mut nested, 1, read.house.as_bytes());
    let kind = match read.selector {
        HouseAclSelector::Guest => 1,
        HouseAclSelector::Subowner => 2,
        HouseAclSelector::Door { .. } => 3,
    };
    scalar(&mut nested, 2, kind);
    if let HouseAclSelector::Door { x, y, floor } = read.selector {
        if !(0..=15).contains(&floor) {
            return Err(Error::Malformed);
        }
        let floor = i64::from(floor);
        let mut p = Vec::new();
        scalar(&mut p, 1, u64::from(x));
        scalar(&mut p, 2, u64::from(y));
        scalar(&mut p, 3, ((floor << 1) ^ (floor >> 63)) as u64);
        bytes(&mut nested, 3, &p);
    }
    let mut out = Vec::new();
    bytes(&mut out, 1, &world);
    bytes(&mut out, 2, town.as_bytes());
    bytes(&mut out, 5, &nested);
    decode_house_query(&out)?;
    Ok(out)
}

pub(super) fn decode_read(body: &[u8]) -> Result<HouseAclRead> {
    let (mut at, mut house, mut kind, mut position) = (0, None, None, None);
    while at < body.len() {
        match read_varint(body, &mut at)? {
            10 => set_once(&mut house, text(read_bytes(body, &mut at)?)?)?,
            16 => set_once(&mut kind, read_varint(body, &mut at)?)?,
            26 => {
                let mut p = Vec::new();
                bytes(&mut p, 1, read_bytes(body, &mut at)?);
                scalar(&mut p, 2, 0);
                let HouseAction::Door { x, y, floor, .. } = list(&p, true)? else {
                    return Err(Error::Malformed);
                };
                set_once(&mut position, HouseAclSelector::Door { x, y, floor })?;
            }
            _ => return Err(Error::Malformed),
        }
    }
    let selector = match (kind, position) {
        (Some(1), None) => HouseAclSelector::Guest,
        (Some(2), None) => HouseAclSelector::Subowner,
        (Some(3), Some(position)) => position,
        _ => return Err(Error::Malformed),
    };
    Ok(HouseAclRead {
        house: house.ok_or(Error::Malformed)?,
        selector,
    })
}

pub fn encode_house_acl_snapshot(snapshot: &HouseAclSnapshot) -> Result<Vec<u8>> {
    if snapshot.members.len() > MAX_MEMBERS {
        return Err(Error::LimitExceeded);
    }
    let mut nested = Vec::new();
    for (index, member) in snapshot.members.iter().enumerate() {
        uuid(member)?;
        if snapshot.members[..index].contains(member) {
            return Err(Error::Malformed);
        }
        bytes(&mut nested, 1, member);
    }
    if !snapshot.member_names.is_empty() && snapshot.member_names.len() != snapshot.members.len() {
        return Err(Error::Malformed);
    }
    for name in &snapshot.member_names {
        if !name.is_empty() {
            member_name(name.as_bytes())?;
        }
        bytes(&mut nested, 3, name.as_bytes());
    }
    if let Some(rules) = &snapshot.guild_selectors {
        if rules.len() > MAX_GUILD_SELECTORS {
            return Err(Error::LimitExceeded);
        }
        let mut selectors = Vec::new();
        for rule in rules {
            if rule.is_empty() || rule.len() > MAX_GUILD_SELECTOR_BYTES {
                return Err(Error::LimitExceeded);
            }
            bytes(&mut selectors, 1, rule.as_bytes());
        }
        bytes(&mut nested, 2, &selectors);
    }
    let mut out = encode_house_result(HouseDisposition::Ok, snapshot.revision);
    bytes(&mut out, 5, &nested);
    if out.len() > MAX_RESULT_BYTES {
        return Err(Error::LimitExceeded);
    }
    Ok(out)
}

pub fn decode_house_acl_snapshot(body: &[u8]) -> Result<HouseAclSnapshot> {
    decode_acl_result(body)?.ok_or(Error::Malformed)
}

/// Decode an ACL read's result. A typed refusal carries no snapshot.
pub fn decode_house_acl_reply(
    body: &[u8],
    guild_snapshot_selected: bool,
) -> Result<Option<HouseAclSnapshot>> {
    let snapshot = decode_acl_result(body)?;
    if snapshot
        .as_ref()
        .is_some_and(|row| row.guild_selectors.is_some() != guild_snapshot_selected)
    {
        return Err(Error::Malformed);
    }
    Ok(snapshot)
}

fn decode_acl_result(body: &[u8]) -> Result<Option<HouseAclSnapshot>> {
    if body.len() > MAX_RESULT_BYTES {
        return Err(Error::LimitExceeded);
    }
    let (mut at, mut disposition, mut revision, mut members) = (0, None, None, None);
    let mut member_names = Vec::new();
    let mut guild_selectors = None;
    while at < body.len() {
        match read_varint(body, &mut at)? {
            8 => set_once(&mut disposition, read_varint(body, &mut at)?)?,
            16 => set_once(&mut revision, read_varint(body, &mut at)?)?,
            42 => {
                let nested = read_bytes(body, &mut at)?;
                let (mut at, mut decoded) = (0, Vec::new());
                while at < nested.len() {
                    match read_varint(nested, &mut at)? {
                        10 => {
                            if decoded.len() == MAX_MEMBERS {
                                return Err(Error::LimitExceeded);
                            }
                            let member = uuid(read_bytes(nested, &mut at)?)?;
                            if decoded.contains(&member) {
                                return Err(Error::Malformed);
                            }
                            decoded.push(member);
                        }
                        26 => {
                            if member_names.len() == MAX_MEMBERS {
                                return Err(Error::LimitExceeded);
                            }
                            let name = read_bytes(nested, &mut at)?;
                            member_names.push(if name.is_empty() {
                                String::new()
                            } else {
                                member_name(name)?
                            });
                        }
                        18 => set_once(
                            &mut guild_selectors,
                            decode_guild_selectors(read_bytes(nested, &mut at)?)?,
                        )?,
                        _ => return Err(Error::Malformed),
                    }
                }
                set_once(&mut members, decoded)?;
            }
            _ => return Err(Error::Malformed),
        }
    }
    let revision = revision.ok_or(Error::Malformed)?;
    match (disposition, members) {
        (Some(disposition), Some(members)) if disposition == HouseDisposition::Ok as u64 => {
            if !member_names.is_empty() && member_names.len() != members.len() {
                return Err(Error::Malformed);
            }
            Ok(Some(HouseAclSnapshot {
                member_names,
                revision,
                members,
                guild_selectors,
            }))
        }
        (Some(disposition), None)
            if disposition == HouseDisposition::Rejected as u64
                || disposition == HouseDisposition::Conflict as u64 =>
        {
            Ok(None)
        }
        _ => Err(Error::Malformed),
    }
}

pub fn encode_house_acl_rules_query(
    world: [u8; 16],
    town: &str,
    read: &HouseAclRead,
) -> Result<Vec<u8>> {
    let mut out = encode_house_acl_read_query(world, town, read)?;
    scalar(&mut out, 6, 1);
    decode_house_query(&out)?;
    Ok(out)
}

pub fn encode_house_acl_rules_snapshot(
    snapshot: &HouseAclSnapshot,
    rules: &HouseAclRules,
) -> Result<Vec<u8>> {
    if rules.lines.len() > 100 {
        return Err(Error::LimitExceeded);
    }
    let mut out = encode_house_acl_snapshot(snapshot)?;
    let mut text = Vec::new();
    for line in &rules.lines {
        bytes(&mut text, 1, line.as_bytes());
    }
    if rules.ordered {
        scalar(&mut text, 2, 1);
    }
    bytes(&mut out, 6, &text);
    if out.len() > MAX_RESULT_BYTES {
        return Err(Error::LimitExceeded);
    }
    Ok(out)
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HouseAclRules {
    pub lines: Vec<String>,
    pub ordered: bool,
}

pub fn decode_house_acl_rules_snapshot(body: &[u8]) -> Result<(HouseAclSnapshot, HouseAclRules)> {
    if body.len() > MAX_RESULT_BYTES {
        return Err(Error::LimitExceeded);
    }
    let mut c = 0;
    while c < body.len() {
        let offset = c;
        match read_varint(body, &mut c)? {
            8 | 16 => {
                read_varint(body, &mut c)?;
            }
            42 => {
                read_bytes(body, &mut c)?;
            }
            50 => {
                let snapshot = decode_house_acl_snapshot(&body[..offset])?;
                let nested = read_bytes(body, &mut c)?;
                if c != body.len() || snapshot.guild_selectors.is_some() {
                    return Err(Error::Malformed);
                }
                let mut at = 0;
                let mut lines = Vec::new();
                let mut ordered = None;
                while at < nested.len() {
                    match read_varint(nested, &mut at)? {
                        10 => rule_line(&mut lines, read_bytes(nested, &mut at)?)?,
                        16 if read_varint(nested, &mut at)? == 1 => set_once(&mut ordered, true)?,
                        _ => return Err(Error::Malformed),
                    }
                }
                return Ok((
                    snapshot,
                    HouseAclRules {
                        lines,
                        ordered: ordered.unwrap_or(false),
                    },
                ));
            }
            _ => return Err(Error::Malformed),
        }
    }
    Err(Error::Malformed)
}
