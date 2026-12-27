//! Downloads the pinned yt-dlp and Deno (`rs/binaries.json`) into a folder,
//! each checked against its SHA-256; a mismatch fails loudly and leaves
//! nothing behind. For a Docker image to bake them in, or to try an import
//! against exactly what an App would fetch on first use.
//!
//!   fetch-binaries <dir>                   this machine's platform
//!   fetch-binaries <dir> linux-aarch64     a named one

use akapela_core::tools::{current_platform, executable, fetch_pinned, manifest};

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(dir), platform, None) = (args.next(), args.next(), args.next()) else {
        eprintln!("usage: fetch-binaries <dir> [platform]");
        std::process::exit(2);
    };
    let manifest = manifest();
    let Some(platform) = platform.or_else(|| current_platform().map(str::to_owned)) else {
        eprintln!("Akapela has no yt-dlp build for this platform; name one of the pinned platforms");
        std::process::exit(2);
    };
    let dir = std::path::PathBuf::from(dir);
    for (name, pinned) in [("yt-dlp", &manifest.yt_dlp), ("deno", &manifest.deno)] {
        if !pinned.platforms.contains_key(&platform) {
            let known: Vec<&String> = pinned.platforms.keys().collect();
            eprintln!("{name} {} is not pinned for {platform}; pinned for {known:?}", pinned.version);
            std::process::exit(2);
        }
        let dest = dir.join(executable(name, &platform));
        match fetch_pinned(pinned, &platform, &dest) {
            Ok(()) => println!("{name} {} for {platform} -> {}", pinned.version, dest.display()),
            Err(error) => {
                eprintln!("{name}: {error}");
                std::process::exit(1);
            }
        }
    }
}
