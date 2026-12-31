//! Lexical credential detection for complete diagnostic records.

pub(super) const PLACEHOLDER: &str = "[record redacted: possible credential]";

const TRIGGERS: &[&str] = &[
    "@",
    "://",
    "pass",
    "pwd",
    "secret",
    "token",
    "ticket",
    "auth",
    "bearer",
    "negotiate",
    "basic ",
    "cookie",
    "session",
    "credential",
    "apikey",
    "api_key",
    "api-key",
    "private",
    "otp",
    "code",
    "key",
    "sig",
    "assertion",
    "verifier",
    "postgres",
    "mysql",
    "redis",
    "mongodb",
    "sslcert",
    "sslkey",
];

/// Ordinary engine and client vocabulary that contains a trigger but never names a credential.
/// Each entry matches only as a complete word, so an unknown word with a trigger still hides
/// the record. Never add a word that can label a value (`key`, `code`, `pass`, `session`).
const ORDINARY: &[&str] = &[
    // Rendering.
    "bypass",
    "compass",
    "compute pass",
    "compute_pass",
    "main_opaque_pass_2d",
    "main_opaque_pass_2d_node",
    "main_transparent_pass_2d",
    "main_transparent_pass_2d_node",
    "prepass",
    "render pass",
    "render passes",
    "render_pass",
    "root signature",
    "vk_ext_private_data",
    // Input and devices.
    "hotkey",
    "hotkeys",
    "hotplug",
    "keyboard",
    "keyframe",
    "keyframes",
    "keymap",
    "monkey",
    // General words.
    "author",
    "authors",
    "codec",
    "codecs",
    "decode",
    "decoder",
    "design",
    "encode",
    "encoder",
    "footprint",
    "hotpatch",
    "redistributable",
    "signal",
    "signalled",
    "signals",
    "significant",
    "unicode",
    "unsigned",
    // Client module names.
    "oteryn_session",
    "session_loop",
    "session_options",
    // Fixed documentation pages the engine prints; any query or user part still hides them.
    "https://bevy.org/learn/errors/",
    "https://github.com/gfx-rs/wgpu",
];

/// Labels whose value is certain to be a short public number: label, fewest and most digits.
const NUMBERED: &[(&str, usize, usize)] = &[
    ("code=e", 4, 4),
    ("error code ", 1, 5),
    ("server_code=", 1, 5),
    ("session_gen=", 1, 20),
];

/// A log event or crash report is one record, including its continuation lines.
pub fn redact(record: &str) -> String {
    if !record.is_ascii() || has_encoding(record.as_bytes()) {
        return PLACEHOLDER.to_owned();
    }

    let lowercase = record.to_ascii_lowercase();
    let checked = mask_ordinary(&lowercase);
    // A line break may stand for the space after a scheme or split a label in two.
    let spaced = checked.replace(|c: char| c.is_ascii_whitespace(), " ");
    let joined = checked.replace(['\r', '\n'], "");
    if TRIGGERS
        .iter()
        .any(|trigger| spaced.contains(trigger) || joined.contains(trigger))
        || has_query(checked.as_bytes())
        || has_opaque_state(record, &lowercase)
    {
        return PLACEHOLDER.to_owned();
    }
    record.to_owned()
}

/// Blanks the ordinary words of an ASCII lowercase record before the trigger search.
fn mask_ordinary(text: &str) -> String {
    let mut masked = text.to_owned();
    let mut mask = |start: usize, end: usize| {
        masked.replace_range(start..end, &".".repeat(end - start));
    };
    for word in ORDINARY {
        for (start, _) in text.match_indices(word) {
            let end = start + word.len();
            let (before, after) = (&text[..start], &text[end..]);
            let whole = !before.ends_with(is_word)
                && (word.ends_with('/') || !after.starts_with(is_word))
                // `render pass\nword=...` may be one split label.
                && !after.starts_with(['\r', '\n']);
            if whole && !labels_a_value(before, after) {
                mask(start, end);
            }
        }
    }
    for (label, fewest, most) in NUMBERED {
        for (start, _) in text.match_indices(label) {
            let after = &text[start + label.len()..];
            let digits = after.bytes().take_while(u8::is_ascii_digit).count();
            let whole = (start == 0 || text[..start].ends_with([' ', '\t', '\n', '(']))
                && (after.len() == digits || after[digits..].starts_with([' ', '\n', ',', ')']));
            if whole && (*fewest..=*most).contains(&digits) {
                mask(start, start + label.len() + digits);
            }
        }
    }
    masked
}

fn is_word(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '_' | '-')
}

/// `word = value` or `word: value`. The colon after a module path (`a::word: message`) and a
/// path separator (`word::item`) are not labels.
fn labels_a_value(before: &str, after: &str) -> bool {
    let next =
        after.trim_start_matches(|c: char| c.is_ascii_whitespace() || matches!(c, '"' | '\''));
    next.starts_with('=')
        || (next.starts_with(':') && !next.starts_with("::") && !before.ends_with("::"))
}

/// A URL query (`path?name`) or a fragment of one (`&name=`), with or without its scheme.
fn has_query(bytes: &[u8]) -> bool {
    let name = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.');
    bytes
        .windows(3)
        .any(|window| matches!(window, [a, b'?', b] if !a.is_ascii_whitespace() && name(*b)))
        || bytes.split(|byte| *byte == b'&').skip(1).any(|part| {
            let length = part.iter().take_while(|byte| name(**byte)).count();
            length > 0 && part.get(length) == Some(&b'=')
        })
}

/// An OAuth `state` outside a URL. Ordinary state names are short or have no digits, so only a
/// long random-looking value counts.
fn has_opaque_state(record: &str, lowercase: &str) -> bool {
    let quote = |c: char| c.is_ascii_whitespace() || matches!(c, '"' | '\'');
    lowercase.match_indices("state").any(|(start, label)| {
        if lowercase[..start].ends_with(is_word) {
            return false;
        }
        let after = record[start + label.len()..].trim_start_matches(quote);
        if !after.starts_with(['=', ':']) {
            return false;
        }
        let value = after.trim_start_matches(|c: char| quote(c) || matches!(c, '=' | ':'));
        let length = value
            .bytes()
            .take_while(|byte| byte.is_ascii_alphanumeric() || b"-_.~+/".contains(byte))
            .count();
        let value = &value[..length];
        length >= 16 && value.contains(|c: char| c.is_ascii_digit())
            || length >= 32 && value.contains(|c: char| c.is_ascii_uppercase())
    })
}

fn has_encoding(bytes: &[u8]) -> bool {
    bytes.windows(3).any(
        |window| matches!(window, [b'%', a, b] if a.is_ascii_hexdigit() && b.is_ascii_hexdigit()),
    ) || has_escape(bytes)
}

/// A backslash escape. The separators of a Windows path are not escapes, but a sequence that
/// decodes to a character still is, inside a path too.
fn has_escape(bytes: &[u8]) -> bool {
    let mut in_path = false;
    for (index, byte) in bytes.iter().enumerate() {
        if b"\"'<>|*?:;,=&%\r\n".contains(byte) {
            in_path = false;
        }
        if *byte != b'\\' {
            continue;
        }
        let (before, after) = (&bytes[..index], &bytes[index + 1..]);
        in_path = in_path || starts_path(before, after);
        match after.first() {
            Some(b'/') => return true,
            Some(next)
                if next.is_ascii_alphanumeric() && (!in_path || is_character_escape(after)) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

/// Whether the backslash between `before` and `after` belongs to `C:\...`, `\\?\C:\...` or a
/// Rust source path such as `apps\client\src\lib.rs`.
fn starts_path(before: &[u8], after: &[u8]) -> bool {
    let drive = match before {
        [drive, b':'] => drive.is_ascii_alphabetic(),
        [.., previous, drive, b':'] => {
            drive.is_ascii_alphabetic() && !previous.is_ascii_alphanumeric() && *previous != b'_'
        }
        _ => false,
    };
    let verbatim = (before.ends_with(br"\?") || before.ends_with(br"\?\"))
        && matches!(after, [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic());
    let length = after
        .iter()
        .take_while(|byte| byte.is_ascii_alphanumeric() || b"_-./\\".contains(byte))
        .count();
    drive || verbatim || after[..length].ends_with(b".rs")
}

/// `\u0041`, `\u{41}` or `\x41`, at the text after the backslash.
fn is_character_escape(after: &[u8]) -> bool {
    let hexadecimal = |digits: &[u8]| digits.iter().all(u8::is_ascii_hexdigit);
    match after {
        [b'u' | b'U', b'{', ..] => true,
        [b'u' | b'U', a, b, c, d, ..] => hexadecimal(&[*a, *b, *c, *d]),
        [b'x' | b'X', a, b, ..] => hexadecimal(&[*a, *b]),
        _ => false,
    }
}

#[cfg(any(test, feature = "test-support"))]
mod startup_tests;

#[cfg(any(test, feature = "test-support"))]
mod tests {
    use super::{PLACEHOLDER, redact};

    #[test]
    fn bearer_and_authorization_header_values_are_removed() {
        assert_eq!(
            redact("Authorization: Bearer eyJhbGciOi.payload.sig"),
            PLACEHOLDER
        );
        assert_eq!(redact("authorization=Basic dXNlcjpwYXNz next"), PLACEHOLDER);
        assert_eq!(redact("sent bearer abc123 to gateway"), PLACEHOLDER);
    }

    #[test]
    fn tokens_and_passwords_are_removed_in_every_pair_form() {
        assert_eq!(
            redact(r#"{"access_token":"a1","refresh_token": "r2","name":"Bob"}"#),
            PLACEHOLDER
        );
        assert_eq!(redact("password=hunter2 user=bob"), PLACEHOLDER);
        assert_eq!(redact("client_secret: s3cr3t"), PLACEHOLDER);
        assert_eq!(redact("session_ticket=T, ok"), PLACEHOLDER);
    }

    #[test]
    fn oauth_codes_and_query_string_secrets_are_removed() {
        assert_eq!(
            redact("GET /callback?code=abc&state=xyz&key=k1#frag"),
            PLACEHOLDER
        );
        assert_eq!(
            redact("https://login.example/authorize?client_id=c&code_verifier=v1"),
            PLACEHOLDER
        );
        assert_eq!(redact("exit code: 3"), PLACEHOLDER);
    }

    #[test]
    fn postgres_urls_and_url_userinfo_are_removed() {
        assert_eq!(
            redact("db postgres://oteryn:pw@db.internal:5432/game?sslmode=require failed"),
            PLACEHOLDER
        );
        assert_eq!(redact("postgresql://localhost/game"), PLACEHOLDER);
        assert_eq!(
            redact("fetch https://user:pass@cdn.example/a/b?x=1"),
            PLACEHOLDER
        );
        assert_eq!(redact("plain https://cdn.example/a@b"), PLACEHOLDER);
    }

    #[test]
    fn ordinary_ascii_text_is_preserved_and_multibyte_text_is_redacted() {
        let text = "Encountered an error in command `Despawn`: Entity despawned";
        assert_eq!(redact(text), text);
        assert_eq!(redact(&format!("{text} — żółw 🐢")), PLACEHOLDER);
        assert_eq!(redact("token=zażółć rest"), PLACEHOLDER);
        assert_eq!(redact(""), "");
        assert_eq!(redact("token="), PLACEHOLDER);
    }

    #[test]
    fn redaction_is_idempotent() {
        let once = redact("Authorization: Bearer x password=y postgres://a:b@c/d ?code=e");
        assert_eq!(redact(&once), once);
    }
}
