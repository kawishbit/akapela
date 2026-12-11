# Aspire orchestrates local development; compose stays the shipping artifact

_Superseded by ADR 0017: the AppHost is gone, and `pnpm dev` (wrapped by `z_dev`) is the development path. Kept for the history of the telemetry design, which stays._

Akapela is two runtimes that must agree on one data directory (ADR 0002), so local development meant two terminals, two package managers, and a data directory each half resolved for itself — a mismatch that surfaces only as a Job that silently never runs. An Aspire AppHost, in `apphost/` with its own package manifest, starts them as local processes with hot reload intact, hands each the same absolute data directory, allocates ports rather than pinning them, and pools their logs in one dashboard. What a contributor configures — that data directory, the published port, an optional Genius token — is an AppHost parameter, so one place answers what can be changed and nothing has to be exported into a shell or hand-edited into a `.env`. A port can be pinned through that parameter when someone wants a stable URL, which is a deliberate opt-out of the allocation above, not a retreat from it.

Telemetry belongs to that overlay too. The app's server, the Worker, and the browser all report into the Dashboard, so an import or a Mix that goes wrong is one view instead of a browser console, a Nuxt terminal, and a Worker terminal read side by side; a Job carries the `traceparent` of the request that enqueued it, which is what makes a click and the ffmpeg run it caused one trace. The price is an OpenTelemetry dependency in each half's development dependencies, which is the one thing this decision said it would not do. It is bounded rather than abandoned: nothing loads unless a collector is configured, and the packages are absent from the app's production build and from the Worker's image, which `uv sync --no-dev` and a `.output` with no `@opentelemetry` in it are what confirm rather than what promise.

It is a development-time overlay and nothing else. `docker compose up` remains what a self-hoster runs and what the Dockerfiles build; the AppHost is never in that path, is not what gets deployed, and adds nothing to what does — its own dependencies stay in `apphost/`, and the only thing it has cost the app's and the Worker's manifests is the development-only telemetry above, which neither production build installs. `pnpm dev` still runs the app alone for anyone who wants neither. The AppHost is authored in TypeScript because this repo is TypeScript and Python, and the Aspire CLI is the only extra tool a contributor installs.

## Considered Options

- A shell script or `concurrently` starting both processes. Rejected: no health, no port allocation, no log correlation, and every contributor's terminal differs.
- Running the compose stack for development. Rejected: rebuilds on every edit and loses hot reload, which is the whole point of a development loop.
- Replacing compose with Aspire's own deployment output. Rejected: self-hosters get one file they can read and edit; Aspire is a tool this project's users should not need.
- An AppHost at the repo root. Rejected: it would merge Aspire's dependencies into the app's manifest and lockfile, and from there into the Docker build.

## Amendment: one runtime now, not two

Worker-to-TypeScript (`.scratch/worker-to-typescript/`) deleted the Python worker; every Job now runs inside the app process, with the separate Job's ONNX inference isolated into its own subprocess rather than a second service. The "two runtimes that must agree on one data directory" problem this ADR opens with is gone — there is one process to start, one manifest, one package manager.

The decision stands anyway: hot reload, health checks (now for the app's own tool prerequisites — ffmpeg, ffprobe, yt-dlp, Node — not a second resource's), the Parameters tab, and the OTel Dashboard are all still worth having for a single process, and none of them come free without an AppHost. `apphost.mts` lost its second resource and the health check that watched it, but kept everything else, including staying out of the app's own manifest — a benefit that was never only about keeping Python's dependencies separate.

What's now genuinely weaker: "an AppHost at the repo root would merge Aspire's dependencies into the app's manifest" was two reasons before (Python isolation, dependency isolation) and is one now. Worth revisiting if `apphost/`'s separateness ever earns its own ADR; not revisited here; this amendment only says why the reasoning changed, not what to do about it.
