//! Imports audio files into a Library, as the Library page does, and lists it.
//!
//! cargo run --release -p akapela-core --example import -- <library dir> <file>...

use std::sync::Arc;
use std::time::Instant;

use akapela_core::Library;
use akapela_core::jobs::Jobs;

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("usage: import <library dir> <file>...");
    let jobs = Jobs::new(Arc::new(Library::open(&dir).expect("open library")));
    for file in args {
        let started = Instant::now();
        let name = std::path::Path::new(&file).file_name().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(&file).expect("read file");
        match jobs.library().start_upload(&name, &bytes) {
            Ok(track) => {
                while jobs.run_once(None).expect("run the import") {}
                let track = jobs.library().track(&track.track.id).expect("the Track");
                println!(
                    "{:?}: {:?}, {} ms, in {:.1?}",
                    track.title,
                    track.import_state,
                    track.duration_ms.unwrap_or(0),
                    started.elapsed()
                );
            }
            Err(e) => println!("{file}: {e}"),
        }
    }
    for track in jobs.library().tracks().expect("list tracks") {
        println!("{}  {:>8} ms  {}", track.id, track.duration_ms.unwrap_or(0), track.title);
    }
}
