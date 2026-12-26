//! Brings a Nuxt-era library over into a new folder and checks the result:
//! every Track's Backing Track decodes, and every Take and Mix is listed.
//!
//!   cargo run -p akapela-core --example bring_over -- <nuxt library> <new library>

use akapela_core::bring_over::bring_over;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [from, to] = args.as_slice() else {
        eprintln!("usage: bring_over <nuxt library> <new library>");
        std::process::exit(2);
    };
    let library = match bring_over(from.as_ref(), to.as_ref()) {
        Ok(library) => library,
        Err(error) => {
            eprintln!("Could not bring the library over: {error}");
            std::process::exit(1);
        }
    };
    let (mut playable, mut takes, mut mixes, mut failed) = (0, 0, 0, 0);
    let tracks = library.tracks().expect("tracks");
    for track in &tracks {
        if track.import_state == akapela_core::ImportState::Ready {
            match library.backing(&track.id) {
                Ok(_) => playable += 1,
                Err(error) => {
                    failed += 1;
                    eprintln!("{} ({}): {error}", track.title, track.id.0);
                }
            }
        }
        for take in library.takes(&track.id).expect("takes") {
            takes += 1;
            mixes += library.mixes(&take.id).expect("mixes").len();
        }
    }
    println!("{} Tracks, {playable} playable, {failed} not; {takes} Takes, {mixes} Mixes", tracks.len());
    if failed > 0 {
        std::process::exit(1);
    }
}
