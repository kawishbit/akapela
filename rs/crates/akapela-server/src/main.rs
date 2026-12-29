//! The Server: one Library, served over HTTP to Connected Apps and the Web App.
//!
//! Configured by environment, as the Nuxt Server was:
//! - `AKAPELA_DATA_DIR` (or `NUXT_DATA_DIR`): the data directory, `./data` by default
//! - `HOST` and `PORT`: where to listen, `0.0.0.0:3000` by default
//!
//! A `.env` in the current directory is read first; variables already set win over it.
//!
//! `--web <dir>` also serves the Web App built there (`scripts/build-web.sh`).

use akapela_core::{Library, LocalBackend, Services};

fn main() {
    // Before the runtime starts any thread: `.env` sets variables the rest reads.
    akapela_core::env_file::load_from_current_dir();
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("Could not start: {error}");
            std::process::exit(1);
        }
    };
    runtime.block_on(serve());
}

async fn serve() {
    let data_dir = std::env::var_os("AKAPELA_DATA_DIR")
        .or_else(|| std::env::var_os("NUXT_DATA_DIR"))
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "data".into());
    let mut args = std::env::args().skip(1);
    let mut web = None;
    while let Some(arg) = args.next() {
        match (arg.as_str(), args.next()) {
            ("--web", Some(dir)) => web = Some(std::path::PathBuf::from(dir)),
            _ => {
                eprintln!("usage: akapela-server [--web <dir>]");
                std::process::exit(2);
            }
        }
    }
    let host = std::env::var("HOST").unwrap_or_else(|_| "0.0.0.0".into());
    let port = std::env::var("PORT").unwrap_or_else(|_| "3000".into());

    // A Nuxt-era library is upgraded where it is, so its database goes aside first.
    match akapela_core::bring_over::copy_aside_before_migrating(&data_dir) {
        Ok(Some(aside)) => println!("Upgrading the library; it was copied first to {}", aside.display()),
        Ok(None) => {}
        Err(error) => {
            eprintln!("Did not upgrade the library in {}, which is untouched: {error}", data_dir.display());
            std::process::exit(1);
        }
    }
    let library = match Library::open(&data_dir) {
        Ok(library) => library,
        Err(error) => {
            eprintln!("Could not open the library in {}: {error}", data_dir.display());
            std::process::exit(1);
        }
    };
    let backend = LocalBackend::new(library, Services::from_env(akapela_core::tools::ToolPaths::from_path()));
    if let Err(error) = backend.runner().start() {
        eprintln!("Could not start the Jobs: {error}");
        std::process::exit(1);
    }
    // After a restore, exit once the answer has had time to go out, for the
    // supervisor (docker compose's `restart: unless-stopped`) to start a
    // fresh process on the restored files.
    let after_restore = akapela_server::AfterRestore(std::sync::Arc::new(|| {
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(250));
            std::process::exit(0);
        });
    }));
    let mut app = akapela_server::router(backend.clone()).layer(axum::Extension(after_restore));
    if let Some(web) = &web {
        if !web.join("index.html").is_file() {
            eprintln!("There is no Web App in {}; build it with scripts/build-web.sh", web.display());
            std::process::exit(1);
        }
        app = akapela_server::with_web(app, web);
    }
    let address = format!("{host}:{port}");
    let listener = match tokio::net::TcpListener::bind(&address).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("Could not listen on {address}: {error}");
            std::process::exit(1);
        }
    };
    println!("Akapela {} on http://{address}, library in {}", akapela_core::api::VERSION, data_dir.display());
    let shutdown = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    let served = axum::serve(listener, app).with_graceful_shutdown(shutdown).await;
    // A running Job finishes; nothing new starts.
    backend.runner().shutdown();
    if let Err(error) = served {
        eprintln!("The Server stopped: {error}");
        std::process::exit(1);
    }
}
