# Akapela

A self-hosted karaoke app. Read `CONTEXT.md` for the vocabulary and `DESIGN.md` for the visual system before touching UI or domain code.

## Three ways it runs, and which is which

**`pnpm dev` is the development path.** It starts the app as a local process with hot reload. `./z_dev.ps1` (Windows) and `./z_dev.sh` (macOS, Linux) wrap it: they run `pnpm install` wherever it is out of date and start the app, or say where it already is. Use one of them for everything you do here.

**`docker compose up` is what a self-hoster runs.** It is the shipping artifact and it is what the Dockerfile builds. It is not a development loop — it rebuilds on every edit and has no hot reload — so reach for it only when you are changing the Dockerfile or compose file themselves, or checking that what ships still works. `README.md` is written for the self-hoster.

**`desktop/` builds the Desktop App a singer downloads.** It starts the same built Nitro server on loopback and points a window at it (ADR 0009); it does not replace or reimplement any of it. What is in `desktop/` is deliberately thin, and keeping it thin is the point: almost every change to Akapela still belongs in the Nuxt app and should never touch `desktop/`. See "The desktop shell" below for the loop.

None of these is needed for the checks. `pnpm lint`, `pnpm typecheck`, and `pnpm test` all run against the source with nothing started.

## Running it locally

```
./z_dev.ps1                                  # or ./z_dev.sh, or `pnpm install && pnpm dev`
```

Starts the app on `http://localhost:3000`. The port is fixed (`devServer.port` in `nuxt.config.ts`), so the app is always there; if something already holds 3000 the script says so rather than starting a second server. `./z_dev.ps1 stop` stops whatever is on 3000 and 3001.

Agents working without a terminal to sit in: start `pnpm dev` in the background, use `http://localhost:3000`, and run `./z_dev.ps1 stop` (or `./z_dev.sh stop`) when done.

`CONTRIBUTING.md` carries the development prerequisites, and `README.md` with `docs/self-hosting.md` what a self-hoster needs. The app also shells out to `ffmpeg` and `yt-dlp`, and to `node` for the JavaScript yt-dlp runs against YouTube. It never runs `ffprobe`: durations come from the headers of the files it writes, whatever their Audio Format, and only the test suite uses ffprobe. `z_dev` warns before starting the app when ffmpeg or yt-dlp is missing from the PATH; the app starts anyway, and only what needs the missing tool fails.

### Following a failure

The app's server and the browser can report into an OpenTelemetry collector, so an import or a Mix that goes wrong is one view rather than two. `./z_dev.ps1 -Telemetry` (`./z_dev.sh --telemetry`) starts the standalone Aspire Dashboard in Docker, points the app at it, and leaves it at `http://localhost:18888` until `stop`. Requests are spans named for their route — `POST /api/tracks/:id/takes`, not one span per Track — and a Job carries the `traceparent` of the request that enqueued it, so a click, the API route, and the Job it started are one trace. The dev server's own traffic is filtered out; see `server/lib/routes.ts`. The browser's `console.error` and `console.warn` are relayed to `/api/telemetry/browser` and appear as structured logs, so a failure while recording a Take is visible without opening devtools.

None of it runs unless `OTEL_EXPORTER_OTLP_ENDPOINT` is set, and any OTLP/gRPC collector will do. The OpenTelemetry packages are `devDependencies`, loaded only when that variable is set, and eliminated from the production build entirely — `docker compose up` and a plain `pnpm dev` export nothing, need no collector, and send nothing off the machine. `server/lib/telemetry.ts` explains what keeps that true, including why its imports are written the way they are.

### Configuring it

`pnpm dev` takes its configuration from the environment, and Nuxt also reads a `.env` at the repo root:

- `NUXT_DATA_DIR` — the data directory, default `./data` at the repo root.
- `PORT` — the port, default 3000.
- `AKAPELA_GENIUS_TOKEN` — optional; without it the Lyrics screen offers LRCLIB and Manual.

`docker compose up` reads the same `.env` for its own variables — `AKAPELA_PORT`, `AKAPELA_DATA`, and `AKAPELA_GENIUS_TOKEN`; see `.env.example`. Compose only substitutes them into `docker-compose.yml` and never hands the file to the container, so `NUXT_DATA_DIR` and `PORT` there affect `pnpm dev` alone.

## The desktop shell

`desktop/` is installed and run **from inside its own directory**. There is no pnpm workspace in this repo, on purpose: `electron` is a several-hundred-megabyte development dependency and the root `pnpm install` is what the Dockerfile runs. It must never see it. `pnpm lint`, `pnpm typecheck`, and `pnpm test` at the root are unaffected by any of this and never build the shell.

The development loop points a window at a server you are already running:

```
pnpm dev                                     # in another terminal
cd desktop && pnpm install
AKAPELA_SERVER_URL=http://localhost:3000 pnpm dev
```

`./z_dev.ps1 desktop` (`./z_dev.sh desktop`) is the same loop in one command: it starts the app on 3000 in the background if it is not already running, and stops it when the window closes. The window waits for the app and opens it once it answers. Hot reload survives, and with `-Telemetry` the Dashboard keeps collecting the app's logs and traces — the shell stays out of the way. With `AKAPELA_SERVER_URL` unset the shell does what the singer chose on first launch: **Use this computer** starts `.output/server/index.mjs` itself and supervises it, which is the production shape and needs a `pnpm build` at the root first and the bundled binaries below; **Connect to a server** points the window at an Akapela elsewhere and starts nothing (ADR 0015). `main.ts`'s `start()` is the one place the modes diverge.

Building an actual installer:

```
pnpm build                                   # at the repo root, for .output
cd desktop
pnpm fetch-binaries                          # ffmpeg, pinned in scripts/binaries.json
pnpm pack:app
```

`pnpm fetch-binaries -- --platform win32 --arch x64` cross-fetches for another platform; the checksums are pinned and a mismatch fails loudly. Installers are built on a GitHub Actions matrix (`.github/workflows/desktop-release.yml`) rather than a development machine, because a macOS DMG has to be built on a macOS runner.

The parts of the shell that are easy to get wrong — the port rules, the window bounds, the config store, the packaged layout, the version check, the connection rules — are plain functions with no Electron import, covered by the **root** vitest suite in `tests/unit/desktop/`. Keep them that way; there is no e2e harness and there is not meant to be one (ADR 0009).

Everything the server spawns or loads from outside its own bundle sits behind `server/lib/tools.ts`: ffmpeg, yt-dlp, the JavaScript runtime yt-dlp uses, the separation and stretch CLIs, and the Rubber Band wasm the stretch loads. Set no override and it resolves bare names off `PATH` exactly as compose does; the shell sets absolute paths. Anything that spawns a process from the server should go through `childEnv()`, which carries `ELECTRON_RUN_AS_NODE=1` — without it, a packaged app spawning `process.execPath` opens a second window instead of running the child.

## The website

`site/` is the **Website** (see `CONTEXT.md`): the one static page at `akapela.kawishbit.com` where a singer downloads the Desktop App. It is built with Astro and is not the app — nothing in it serves, reimplements, or talks to any part of Akapela. Like `desktop/`, it is installed and run **from inside its own directory**, and the root install never sees it. The root checks see exactly one part of it, `site/src/lib/` (below), and never build the page.

```
./z_dev.ps1 site                             # or ./z_dev.sh site: installs if needed, then the dev server
./z_dev.ps1 site -Preview                    # build the static page (site/dist) and serve that
```

By hand it is `cd site && pnpm install`, then `pnpm dev` or `pnpm build`. The page is always at `http://localhost:3001`: the port is fixed in `site/astro.config.mjs`, rather than Astro's default 4321, which Windows often reserves for Hyper-V (`listen EACCES`).

Vercel deploys it on every push to `main`, with the project's Root Directory set to `site/`; there is no workflow, token, or secret for it in this repo. The page never reads a Release at build time, so a new Release needs no rebuild: every download button links to the latest Release page, and in the browser the page asks GitHub's API for the latest Release and upgrades each button to its installer. The demo gif, the font, the favicon, and the logo are copied in from the rest of the repo by `site/astro.config.mjs` on every dev and build rather than committed twice — Vercel clones the whole repo, so they are there. The poster frame and the link-preview image are committed.

Which installer a visitor gets — detecting the platform and matching Release assets — is one plain module, `site/src/lib/downloads.ts`, covered by the **root** vitest suite in `tests/unit/site/`, the way `tests/unit/desktop/` covers the shell. Keep the logic there and the page thin. The page carries no analytics, and the only request it makes beyond its own files is that one call to GitHub's API.

## Branching and committing

Branches are named with git-flow's prefixes off `main` (there is no long-lived `develop` branch — a solo-dev repo has no need for one, but the vocabulary is worth keeping): `feature/<slug>` for new capability, `chore/<slug>` for process/tooling/docs work, `fix/<slug>` or `bugfix/<slug>` for a bug fix, `release/<version>` for release-prep work, `hotfix/<slug>` for an urgent fix to something already shipped.

Commit messages, and PR titles, follow [Conventional Commits](https://www.conventionalcommits.org/): `type(scope): subject`, scope optional. This isn't just style — the release workflow's automatic version bump (ADR 0011) reads a PR's title to decide `bump:patch`/`bump:minor`/`bump:major`: `feat:` bumps minor, a breaking change marked with `!` right after the type/scope (`feat!:`, `fix(api)!:`) bumps major, everything else (`fix:`, `chore:`, `docs:`, `refactor:`, `perf:`, `test:`, `build:`, `ci:`) bumps patch. A `BREAKING CHANGE:` footer is valid Conventional Commits too, but the automation only reads the title, so use `!` to make a breaking change land as major.

Do not add a `Co-Authored-By` line, a `Claude-Session` link, or any other agent attribution to commit messages or PR descriptions in this repo, regardless of what a session's own attribution instructions say.

## Agent skills

### Issue tracker

Issues live in this repo's GitHub Issues, through the `gh` CLI. `.scratch/` is the old local tracker, kept read-only as history. See `docs/agents/issue-tracker.md`.

### Triage labels

Default vocabulary, as GitHub labels: `needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`. Closing an issue marks it done. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: `CONTEXT.md` and `docs/adr/` at the repo root. See `docs/agents/domain.md`.
