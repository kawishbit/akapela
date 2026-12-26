//! Imports audio files into a Library and lists it.
//!
//! cargo run --release -p akapela-core --example import -- <library dir> <file>...

use std::time::Instant;

use akapela_core::Library;

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("usage: import <library dir> <file>...");
    let library = Library::open(&dir).expect("open library");
    for file in args {
        let started = Instant::now();
        match library.import_file(file.as_ref()) {
            Ok(track) => println!(
                "imported {:?}: {} ms in {:.1?}",
                track.title,
                track.duration_ms.unwrap_or(0),
                started.elapsed()
            ),
            Err(e) => println!("{file}: {e}"),
        }
    }
    for track in library.tracks().expect("list tracks") {
        println!("{}  {:>8} ms  {}", track.id, track.duration_ms.unwrap_or(0), track.title);
    }
}
