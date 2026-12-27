//! The programs Akapela runs but does not build: yt-dlp, and Deno, the
//! JavaScript runtime yt-dlp needs for YouTube's player challenges.
//!
//! Where they are found is one seam, `ToolPaths`: an environment override per
//! tool (`AKAPELA_YTDLP`, `AKAPELA_JS_RUNTIME`), else Akapela's own copies in
//! the library's `cache/bin` when it manages them (the desktop Apps), else the
//! bare names off `PATH` (the Server's image, and development). Which builds
//! are fetched is `rs/binaries.json`, pinned by SHA-256; a mismatch is an error.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::{Error, ErrorCode, Result};

/// The pinned builds, compiled in so a desktop App fetches exactly what was reviewed.
const MANIFEST: &str = include_str!("../../../binaries.json");

/// Where Akapela keeps the tools it manages, under the library.
pub const TOOLS_DIRNAME: &str = "cache/bin";

#[derive(Clone, Debug, Deserialize)]
pub struct Manifest {
    #[serde(rename = "yt-dlp")]
    pub yt_dlp: Pinned,
    pub deno: Pinned,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Pinned {
    pub version: String,
    pub platforms: std::collections::BTreeMap<String, Asset>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Asset {
    pub url: String,
    pub sha256: String,
    /// The file inside a zip archive; absent when the asset is the program itself.
    #[serde(default)]
    pub member: Option<String>,
}

pub fn manifest() -> Manifest {
    serde_json::from_str(MANIFEST).expect("rs/binaries.json parses")
}

/// This build's platform as the manifest names it, or `None` where yt-dlp has no build (Android).
pub fn current_platform() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some("windows-x86_64"),
        ("macos", "aarch64") => Some("macos-aarch64"),
        ("linux", "x86_64") => Some("linux-x86_64"),
        ("linux", "aarch64") => Some("linux-aarch64"),
        _ => None,
    }
}

/// A program's file name on a platform: `.exe` on Windows.
pub fn executable(name: &str, platform: &str) -> String {
    if platform.starts_with("windows") { format!("{name}.exe") } else { name.to_owned() }
}

fn override_path(variable: &str) -> Option<PathBuf> {
    std::env::var(variable)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// Where yt-dlp and its JavaScript runtime are, and whether they are Akapela's to fetch and replace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolPaths {
    pub yt_dlp: PathBuf,
    /// Deno, handed to yt-dlp outright; `None` lets yt-dlp look on `PATH`.
    pub js_runtime: Option<PathBuf>,
    /// The folder Akapela fetches its own copies into, when it manages them.
    pub managed_dir: Option<PathBuf>,
}

impl ToolPaths {
    /// The bare names off `PATH`, unless overridden: the Server's image and development.
    pub fn from_path() -> ToolPaths {
        ToolPaths {
            yt_dlp: override_path("AKAPELA_YTDLP").unwrap_or_else(|| PathBuf::from("yt-dlp")),
            js_runtime: override_path("AKAPELA_JS_RUNTIME"),
            managed_dir: None,
        }
    }

    /// Akapela's own copies in `dir`, fetched on first use: the desktop Apps.
    /// An override still wins, and a tool overridden is not Akapela's to replace.
    pub fn managed(dir: PathBuf) -> ToolPaths {
        let platform = current_platform().unwrap_or("linux-x86_64");
        let yt_dlp = override_path("AKAPELA_YTDLP");
        let managed = yt_dlp.is_none();
        ToolPaths {
            yt_dlp: yt_dlp.unwrap_or_else(|| dir.join(executable("yt-dlp", platform))),
            js_runtime: Some(
                override_path("AKAPELA_JS_RUNTIME").unwrap_or_else(|| dir.join(executable("deno", platform))),
            ),
            managed_dir: managed.then_some(dir),
        }
    }

    /// Whether yt-dlp is Akapela's own, so Settings may replace it.
    pub fn is_managed(&self) -> bool {
        self.managed_dir.is_some()
    }

    /// Fetches the pinned yt-dlp and Deno the first time an import needs
    /// them. Does nothing where Akapela does not manage its tools.
    pub fn ensure(&self) -> Result<()> {
        let Some(dir) = &self.managed_dir else { return Ok(()) };
        let platform = current_platform().ok_or_else(no_build)?;
        let manifest = manifest();
        if !self.yt_dlp.exists() {
            fetch_pinned(&manifest.yt_dlp, platform, &self.yt_dlp)?;
        }
        if let Some(deno) = self.js_runtime.as_ref().filter(|deno| deno.starts_with(dir) && !deno.exists()) {
            fetch_pinned(&manifest.deno, platform, deno)?;
        }
        Ok(())
    }

    /// Replaces Akapela's own yt-dlp with the latest release, and says which version landed.
    pub fn update_yt_dlp(&self) -> Result<String> {
        if !self.is_managed() {
            return Err(Error::new(
                ErrorCode::ytDlpNotManaged,
                "This Akapela does not manage its own yt-dlp. Rebuild the image to update it.",
            ));
        }
        let platform = current_platform().ok_or_else(no_build)?;
        let pinned = manifest().yt_dlp;
        let asset = pinned.platforms.get(platform).ok_or_else(no_build)?;
        let name = asset.url.rsplit('/').next().unwrap_or_default();
        let latest = format!("https://github.com/yt-dlp/yt-dlp/releases/latest/download/{name}");
        let bytes = download(&latest)?;
        install(&bytes, &self.yt_dlp)?;
        Ok(read_version(&self.yt_dlp))
    }
}

fn no_build() -> Error {
    Error::new(ErrorCode::ytDlpDownloadFailed, "Akapela has no yt-dlp build for this platform.")
}

fn download_failed(detail: impl std::fmt::Display) -> Error {
    Error::new(
        ErrorCode::ytDlpDownloadFailed,
        format!("could not download the tools Akapela fetches the first time you import from YouTube: {detail}"),
    )
}

/// The bytes at `url`. Blocks: called from a Job's thread or a tool's `main`, never from async code.
pub fn download(url: &str) -> Result<Vec<u8>> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(download_failed)?;
    runtime.block_on(async {
        let response = reqwest::Client::new()
            .get(url)
            .header("user-agent", concat!("Akapela/", env!("CARGO_PKG_VERSION")))
            .send()
            .await
            .map_err(download_failed)?;
        if !response.status().is_success() {
            return Err(download_failed(format!("HTTP {} from {url}", response.status().as_u16())));
        }
        Ok(response.bytes().await.map_err(download_failed)?.to_vec())
    })
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The program inside a pinned asset, once its checksum has been checked.
pub fn verified_program(asset: &Asset, bytes: &[u8]) -> Result<Vec<u8>> {
    let actual = sha256_hex(bytes);
    if !actual.eq_ignore_ascii_case(&asset.sha256) {
        return Err(download_failed(format!(
            "{} has SHA-256 {actual}, but rs/binaries.json pins {}",
            asset.url, asset.sha256
        )));
    }
    let Some(member) = &asset.member else { return Ok(bytes.to_vec()) };
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(download_failed)?;
    let mut file = archive.by_name(member).map_err(|e| download_failed(format!("{member} in {}: {e}", asset.url)))?;
    let mut program = Vec::new();
    file.read_to_end(&mut program).map_err(download_failed)?;
    Ok(program)
}

/// Downloads one pinned program for `platform` to `dest`, checked against its SHA-256.
pub fn fetch_pinned(pinned: &Pinned, platform: &str, dest: &Path) -> Result<()> {
    let asset = pinned.platforms.get(platform).ok_or_else(no_build)?;
    let program = verified_program(asset, &download(&asset.url)?)?;
    install(&program, dest)
}

/// Writes a program to `dest` by way of a temporary name, so an interrupted
/// download never leaves half a binary behind, and makes it executable.
pub fn install(program: &[u8], dest: &Path) -> Result<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let part = dest.with_extension("part");
    std::fs::write(&part, program)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755))?;
    }
    std::fs::rename(&part, dest)?;
    Ok(())
}

/// What `yt-dlp --version` says, or `unknown` when it will not answer.
pub fn read_version(yt_dlp: &Path) -> String {
    let mut command = std::process::Command::new(yt_dlp);
    command.arg("--version");
    crate::ytdlp::hide_window(&mut command);
    command
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .filter(|version| !version.is_empty())
        .unwrap_or_else(|| "unknown".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_platform_pins_both_tools_with_a_checksum() {
        let manifest = manifest();
        for platform in ["windows-x86_64", "macos-aarch64", "linux-x86_64", "linux-aarch64"] {
            for (tool, pinned) in [("yt-dlp", &manifest.yt_dlp), ("deno", &manifest.deno)] {
                let asset = pinned.platforms.get(platform).unwrap_or_else(|| panic!("{tool} on {platform}"));
                assert_eq!(asset.sha256.len(), 64, "{tool} on {platform}");
                assert!(asset.url.contains(&pinned.version), "{tool} on {platform} names its version");
            }
            assert!(manifest.deno.platforms[platform].member.is_some(), "Deno ships zipped");
        }
    }

    #[test]
    fn a_checksum_that_does_not_match_fails_loudly() {
        let asset = Asset { url: "https://example.com/yt-dlp".into(), sha256: "00".repeat(32), member: None };
        let error = verified_program(&asset, b"not yt-dlp").unwrap_err();
        assert_eq!(error.code(), ErrorCode::ytDlpDownloadFailed);
        assert!(error.message.contains("pins"), "{}", error.message);

        let good = Asset { sha256: sha256_hex(b"yt-dlp"), ..asset };
        assert_eq!(verified_program(&good, b"yt-dlp").unwrap(), b"yt-dlp");
    }

    #[test]
    fn a_zipped_program_comes_out_of_its_archive() {
        let mut bytes = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut bytes));
            zip.start_file("deno.exe", zip::write::SimpleFileOptions::default()).unwrap();
            std::io::Write::write_all(&mut zip, b"deno").unwrap();
            zip.finish().unwrap();
        }
        let asset = Asset { url: "u".into(), sha256: sha256_hex(&bytes), member: Some("deno.exe".into()) };
        assert_eq!(verified_program(&asset, &bytes).unwrap(), b"deno");
    }

    #[test]
    fn managed_tools_live_in_the_library_and_only_they_can_be_updated() {
        let dir = PathBuf::from("lib/cache/bin");
        let managed = ToolPaths::managed(dir.clone());
        if std::env::var_os("AKAPELA_YTDLP").is_none() {
            assert!(managed.is_managed());
            assert!(managed.yt_dlp.starts_with(&dir));
        }
        let path = ToolPaths { yt_dlp: "yt-dlp".into(), js_runtime: None, managed_dir: None };
        assert_eq!(path.update_yt_dlp().unwrap_err().code(), ErrorCode::ytDlpNotManaged);
        assert!(path.ensure().is_ok(), "nothing to fetch where Akapela does not manage its tools");
        assert_eq!(executable("deno", "windows-x86_64"), "deno.exe");
        assert_eq!(executable("deno", "macos-aarch64"), "deno");
    }
}
