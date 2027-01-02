//! The `<source>` part of a release id (`RELEASE-VERSIONING-2026-12-23.md` §2) and the release id
//! of the game server. Shared by `build.rs`.

const CHANNELS: [&str; 3] = ["dev", "preproduction", "stable"];
const ROUTES: [&str; 2] = ["ci", "rel"];
/// The client refuses a longer release id (`crates/client-play/src/build_info.rs`).
const MAX_RELEASE_ID_BYTES: usize = 50;

/// `<source>`: `<channel>.<route>.g<first 12 digits of the 40-digit OTERYN_BUILD_SHA>`. The
/// channel (`OTERYN_BUILD_CHANNEL`) defaults to `dev`, the route (`OTERYN_BUILD_ROUTE`) to `ci`.
/// Without a commit it is `dev.local.g000000000000`: a development build makes no source
/// identity claim and stays stable across commits.
pub fn resolve(
    sha: Option<&str>,
    channel: Option<&str>,
    route: Option<&str>,
) -> Result<String, String> {
    let Some(sha) = sha else {
        if channel.is_some() || route.is_some() {
            return Err("OTERYN_BUILD_CHANNEL and OTERYN_BUILD_ROUTE need OTERYN_BUILD_SHA".into());
        }
        return Ok("dev.local.g000000000000".to_owned());
    };
    if sha.len() != 40 || !sha.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("OTERYN_BUILD_SHA must be exactly 40 hexadecimal digits".to_owned());
    }
    let channel = channel.unwrap_or("dev");
    if !CHANNELS.contains(&channel) {
        return Err(format!("OTERYN_BUILD_CHANNEL must be one of {CHANNELS:?}"));
    }
    let route = route.unwrap_or("ci");
    if !ROUTES.contains(&route) {
        return Err(format!("OTERYN_BUILD_ROUTE must be one of {ROUTES:?}"));
    }
    Ok(format!(
        "{channel}.{route}.g{}",
        sha[..12].to_ascii_lowercase()
    ))
}

/// `<x.y.z>+<source>` with the `version` of the game server's `Cargo.toml`.
pub fn server_release_id(manifest: &str, source: &str) -> Result<String, String> {
    let version = manifest
        .lines()
        .skip_while(|line| line.trim_end() != "[package]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .find_map(|line| line.strip_prefix("version = \"")?.split_once('"'))
        .map(|(version, _)| version)
        .ok_or("the game server's [package] needs its own `version = \"x.y.z\"`")?;
    let number = |part: &str| {
        !part.is_empty()
            && part.bytes().all(|byte| byte.is_ascii_digit())
            && (part == "0" || !part.starts_with('0'))
    };
    if version.split('.').count() != 3 || !version.split('.').all(number) {
        return Err(format!(
            "game server version {version:?} is not `<x>.<y>.<z>`"
        ));
    }
    let release_id = format!("{version}+{source}");
    if release_id.len() > MAX_RELEASE_ID_BYTES {
        return Err(format!(
            "release id {release_id:?} is longer than {MAX_RELEASE_ID_BYTES} bytes"
        ));
    }
    Ok(release_id)
}

#[cfg(test)]
mod tests {
    use super::{resolve, server_release_id};

    const SHA: &str = "0123456789ABCDEF0123456789abcdef01234567";
    const LOCAL: &str = "dev.local.g000000000000";

    #[test]
    fn a_set_sha_gives_channel_route_and_twelve_lowercase_digits() {
        assert_eq!(
            resolve(Some(SHA), None, None),
            Ok("dev.ci.g0123456789ab".to_owned())
        );
        assert_eq!(
            resolve(Some(SHA), Some("preproduction"), Some("rel")),
            Ok("preproduction.rel.g0123456789ab".to_owned())
        );
    }

    #[test]
    fn an_unset_sha_gives_a_stable_development_source() {
        assert_eq!(resolve(None, None, None), Ok(LOCAL.to_owned()));
        // A channel or route without a commit would be lost.
        assert!(resolve(None, Some("stable"), None).is_err());
        assert!(resolve(None, None, Some("rel")).is_err());
    }

    #[test]
    fn a_channel_or_route_outside_the_grammar_fails_the_build() {
        for bad in ["", "beta", "Stable", "local"] {
            assert!(resolve(Some(SHA), Some(bad), None).is_err(), "{bad:?}");
            assert!(resolve(Some(SHA), None, Some(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_value_that_is_not_forty_hex_digits_fails_the_build() {
        for bad in [
            "",
            "abc",
            &SHA[..39],
            &format!("{SHA}0"),
            &SHA.replace('0', "g"),
        ] {
            assert!(resolve(Some(bad), None, None).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_server_release_id_takes_the_version_of_the_server_package() {
        let manifest = "[package]\nname = \"s\"\nversion = \"10.2.3\" # own\n\n[dependencies]\nversion = \"9.9.9\"\n";
        assert_eq!(
            server_release_id(manifest, LOCAL),
            Ok(format!("10.2.3+{LOCAL}"))
        );
        for bad in [
            "[package]\nversion.workspace = true\n\n[x]\nversion = \"1.2.3\"\n",
            "[package]\nversion = \"1.2\"\n",
            "[package]\nversion = \"1.02.3\"\n",
            "[package]\nversion = \"1.2.3-rc1\"\n",
            "[package]\nversion = \"1000000.1000000.100000\"\n",
        ] {
            assert!(
                server_release_id(bad, "preproduction.rel.g0123456789ab").is_err(),
                "{bad:?}"
            );
        }
    }
}
