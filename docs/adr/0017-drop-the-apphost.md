# Drop the AppHost; `pnpm dev` is the development path

_Supersedes ADR 0007._

ADR 0007 brought in an Aspire AppHost because local development meant two runtimes, the Nuxt app and the Python Worker, that had to agree on one data directory. Its amendment recorded that the Worker was gone and kept the AppHost anyway, for hot reload, health checks, the Parameters tab, and the Dashboard. Taken one at a time, little of that was the AppHost's own:

- **Hot reload** is `nuxt dev`'s, and `pnpm dev` has it without an AppHost.
- **The health checks** were a PATH probe for ffmpeg, yt-dlp, and Node. `z_dev.ps1` / `z_dev.sh` make the same check before starting the app.
- **The Parameters** were three values (data directory, port, Genius token) that the app already reads from its environment as `NUXT_DATA_DIR`, `PORT`, and `AKAPELA_GENIUS_TOKEN`. Nuxt reads a `.env` at the repo root in development, so a contributor sets them the way a self-hoster does, with no second mechanism kept in user secrets.
- **The Dashboard** is the one thing of real value, and it never needed the AppHost: the app turns telemetry on whenever `OTEL_EXPORTER_OTLP_ENDPOINT` is set. `z_dev -Telemetry` runs the standalone Aspire Dashboard in Docker and sets that variable.

What the AppHost cost was real by comparison: an extra CLI to install, a third `pnpm install` in `apphost/`, a generated `.aspire/modules/` to keep out of lint, a configuration path (`aspire secret set Parameters:…`) different from compose's, and a second way of starting the dev server that collided with the first over `.nuxt/`.

So the AppHost is deleted. `pnpm dev`, wrapped by `z_dev`, is the development path; `docker compose up` remains what a self-hoster runs, unchanged.

## Telemetry stays

The OpenTelemetry wiring is untouched: request spans, a Job carrying the `traceparent` of the request that enqueued it, and the browser's console relayed as logs. It was never Aspire-specific; any OTLP/gRPC collector works, and it remains off, unloaded, and absent from the production build unless an endpoint is configured. The Dashboard is now a container started on request rather than a process every development run starts.

## Considered Options

- **Keep the AppHost (ADR 0007 as amended).** Rejected: its remaining benefits are each available without it, and the two ways of starting a dev server kept colliding.
- **Drop the telemetry with it.** Rejected for now: the traces are what make a failed import or Mix one view instead of three, and keeping them costs nothing at runtime when nothing is collecting. Worth revisiting if nobody turns `-Telemetry` on.
