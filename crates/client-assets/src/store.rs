use crate::error::AssetError;
use crate::world::{ITEM_SUPPLEMENT_MANIFEST, ITEM_SUPPLEMENT_SHA256};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The 15.30 `appearances` file is 5,017,996 bytes.
pub const MAX_APPEARANCES_BYTES: u64 = 8 * 1024 * 1024;
/// `catalog-content.json` is 1,042,224 bytes.
pub const MAX_CATALOG_BYTES: u64 = 2 * 1024 * 1024;
/// A compressed sprite sheet.
pub const MAX_COMPRESSED_SHEET_BYTES: u64 = 2 * 1024 * 1024;
/// A decompressed sprite sheet: a 384x384 RGBA bitmap plus header slack.
pub const MAX_DECOMPRESSED_SHEET_BYTES: usize = 384 * 384 * 4 + 65_536;
/// The 15.30 manifest lists 6,249 files.
pub const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Deserialize)]
struct RawManifest {
    #[serde(default)]
    boss_area_effects: Vec<u32>,
    files: Vec<RawManifestFile>,
}

#[derive(Deserialize)]
struct RawManifestFile {
    name: String,
    sha256: String,
}

/// An asset directory plus the manifest that pins every file in it.
#[derive(Debug, Clone)]
pub struct AssetStore {
    effects: crate::EffectCatalog,
    dir: PathBuf,
    manifest: HashMap<String, String>,
}

impl AssetStore {
    #[must_use]
    pub const fn effects(&self) -> &crate::EffectCatalog {
        &self.effects
    }
    /// Opens `dir` against the manifest file at `manifest_path`.
    pub fn open(dir: &Path, manifest_path: &Path) -> Result<Self, AssetError> {
        Self::open_manifest(dir, manifest_path, None)
    }

    /// Opens `dir` against the manifest at `manifest_path`, refusing a manifest whose bytes
    /// do not hash to `manifest_sha256`, so the directory cannot supply its own trust root.
    /// CRLF is read as LF first, so a Windows checkout of the repository still matches.
    pub fn open_pinned(
        dir: &Path,
        manifest_path: &Path,
        manifest_sha256: &str,
    ) -> Result<Self, AssetError> {
        Self::open_manifest(dir, manifest_path, Some(manifest_sha256))
    }

    fn open_manifest(
        dir: &Path,
        manifest_path: &Path,
        pinned: Option<&str>,
    ) -> Result<Self, AssetError> {
        let mut raw = Self::read_manifest(manifest_path, pinned)?;
        // Metadata-only stores (for example sound) have no graphics catalogue.
        if raw
            .files
            .iter()
            .any(|file| file.name == crate::catalog::CATALOG_FILE)
        {
            let path = manifest_path.with_file_name(ITEM_SUPPLEMENT_MANIFEST);
            let supplement = Self::read_manifest(&path, Some(ITEM_SUPPLEMENT_SHA256))?;
            raw.files.extend(supplement.files);
        }
        let label = manifest_path.display().to_string();
        let effects = crate::EffectCatalog::from_ids(raw.boss_area_effects).map_err(|reason| {
            AssetError::Malformed {
                file: label.clone(),
                reason: reason.into(),
            }
        })?;
        let mut manifest = HashMap::with_capacity(raw.files.len());
        for file in raw.files {
            if manifest
                .insert(file.name, file.sha256.to_ascii_lowercase())
                .is_some()
            {
                return Err(AssetError::Malformed {
                    file: label,
                    reason: "duplicate asset name".into(),
                });
            }
        }
        Ok(Self {
            effects,
            dir: dir.to_path_buf(),
            manifest,
        })
    }

    fn read_manifest(
        manifest_path: &Path,
        pinned: Option<&str>,
    ) -> Result<RawManifest, AssetError> {
        let label = manifest_path.display().to_string();
        let bytes = read_bounded(manifest_path, MAX_MANIFEST_BYTES, &label)?;
        if pinned.is_some_and(|expected| !text_sha256(&bytes).eq_ignore_ascii_case(expected)) {
            return Err(AssetError::HashMismatch { file: label });
        }
        serde_json::from_slice(&bytes).map_err(|error| AssetError::Malformed {
            file: label.clone(),
            reason: error.to_string(),
        })
    }

    /// File names from the verified manifest, including satellite and minimap chunks.
    pub fn file_names(&self) -> impl Iterator<Item = &str> {
        self.manifest.keys().map(String::as_str)
    }
    /// Decodes one hash-verified 512-pixel world map chunk.
    pub fn map_chunk(&self, name: &str) -> Result<Vec<u8>, AssetError> {
        let bytes = self.read_verified(name, MAX_COMPRESSED_SHEET_BYTES)?;
        crate::sheets::decode_bitmap(name, &bytes, 512)
    }
    /// Reads `name` from the asset directory and checks it against its manifest `sha256`.
    /// The hash token inside a file name is never the check.
    pub fn read_verified(&self, name: &str, max_bytes: u64) -> Result<Vec<u8>, AssetError> {
        if !is_plain_file_name(name) {
            return Err(AssetError::UnsafeFileName {
                file: name.to_owned(),
            });
        }
        let expected = self
            .manifest
            .get(name)
            .ok_or_else(|| AssetError::NotInManifest {
                file: name.to_owned(),
            })?;
        let bytes = read_bounded(&self.dir.join(name), max_bytes, name)?;
        if &sha256_hex(&bytes) != expected {
            return Err(AssetError::HashMismatch {
                file: name.to_owned(),
            });
        }
        Ok(bytes)
    }
}

pub(crate) fn is_plain_file_name(name: &str) -> bool {
    !(name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0'))
}

/// The lowercase hex sha256 of a text file with CRLF read as LF, so a Windows checkout of the
/// repository hashes like the committed file.
#[must_use]
pub fn text_sha256(bytes: &[u8]) -> String {
    sha256_hex(&lf_only(bytes))
}

fn lf_only(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    for (index, byte) in bytes.iter().enumerate() {
        if !(*byte == b'\r' && bytes.get(index + 1) == Some(&b'\n')) {
            out.push(*byte);
        }
    }
    out
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn read_bounded(path: &Path, max_bytes: u64, label: &str) -> Result<Vec<u8>, AssetError> {
    crate::metrics::timed(
        "asset_read",
        || measured_read(path, max_bytes, label),
        Vec::len,
    )
}
fn measured_read(path: &Path, max_bytes: u64, label: &str) -> Result<Vec<u8>, AssetError> {
    let io_error = |error: std::io::Error| AssetError::Io {
        file: label.to_owned(),
        message: error.to_string(),
    };
    let file = File::open(path).map_err(io_error)?;
    let mut bytes = Vec::new();
    // One byte past the bound tells an oversized file from one that exactly fits.
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    if bytes.len() as u64 > max_bytes {
        return Err(AssetError::TooLarge {
            file: label.to_owned(),
            limit: max_bytes,
        });
    }
    Ok(bytes)
}
