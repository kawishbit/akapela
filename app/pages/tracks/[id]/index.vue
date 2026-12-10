<script setup lang="ts">
import { Layers, ListPlus, Loader2, Mic2, Pause, Pencil, Play, XCircle } from 'lucide-vue-next'
import type { ErrorText } from '~/utils/errors'

const { t } = useI18n()
const route = useRoute()
const id = computed(() => String(route.params.id))
const player = usePlayer()
const playerState = player.state

const POLL_MS = 1000

const { track, error, notFound, refresh } = useTrackDetail(id)
const { ask: askToQueue } = useAddToQueue()

// Keep the page current while the worker is still importing, separating, or
// rendering a Mix.
const active = computed(() =>
  track.value?.importState === 'importing'
  || track.value?.separationState === 'separating'
  || (track.value?.mixes.some(mix => mix.job && (mix.job.state === 'queued' || mix.job.state === 'running')) ?? false),
)
let timer: ReturnType<typeof setTimeout> | undefined
function stopPolling() {
  if (timer) clearTimeout(timer)
  timer = undefined
}
function schedulePoll() {
  stopPolling()
  if (!active.value) return
  timer = setTimeout(async () => {
    await refresh()
    schedulePoll()
  }, POLL_MS)
}
watch(active, schedulePoll, { immediate: true })
onBeforeUnmount(stopPolling)

// Opening a ready Track makes it the player's current one, so play is a tap away.
// Loading starts after hydration so the server and client render the same button.
onMounted(() => {
  watch(track, (value) => {
    if (value?.importState === 'ready') player.open(value)
  }, { immediate: true })
})

const isCurrent = computed(() => playerState.value.track?.id === id.value)
const adjustments = computed(() => (isCurrent.value ? playerState.value.adjustments : track.value?.adjustments) ?? null)

const sourceLabel = computed(() => {
  if (!track.value) return ''
  return track.value.sourceKind === 'youtube'
    ? t('track.fromYoutube')
    : t('track.uploadedFrom', { file: track.value.sourceRef })
})

const failure = computed(() => track.value?.job ? describeJobFailure(track.value.job, t) : null)

/** A Playlist Import's Track that found nothing on YouTube: retrying it needs a link from the singer. */
const needsLink = computed(() => track.value?.sourceKind === 'youtube' && !track.value.sourceRef)

const retrying = ref(false)
const actionError = ref<ErrorText | null>(null)
async function retry() {
  if (!track.value) return
  retrying.value = true
  actionError.value = null
  try {
    await $fetch(`/api/tracks/${track.value.id}/retry`, { method: 'POST' })
    await refresh()
  }
  catch (e) {
    actionError.value = describeError(e, t)
  }
  finally {
    retrying.value = false
  }
}

const editing = ref(false)
async function onEdited() {
  editing.value = false
  await refresh()
}

// The Stem Levels are faders on the Mixing desk, beside Pitch, Tempo and the effects.
const stemLevels = useTrackStemLevels(() => track.value, () => void refresh())

/** What the poster says about the Backing Track: Stems and the model that made them, or the original audio. */
const backingLabel = computed(() => {
  const current = track.value
  if (!current) return null
  if (current.backingSource === 'stems' && current.stemsModel) {
    return t('track.onStems', { model: separationModelExplanation(current.stemsModel, t).label })
  }
  return t('backingSources.original')
})

useHead(() => ({ title: track.value ? t('app.pageTitle', { page: track.value.title }) : 'Akapela' }))
</script>

<template>
  <main class="mx-auto max-w-7xl px-4 pb-44 pt-4 sm:px-6 sm:pb-32">
    <section
      v-if="notFound"
      class="flex flex-col items-center rounded-[24px] bg-surface px-6 py-16 text-center"
    >
      <h1 class="text-2xl font-extrabold tracking-tight">
        {{ t('track.notFound') }}
      </h1>
      <p class="mt-2 text-sm text-text-muted">
        {{ t('track.notFoundBody') }}
      </p>
      <NuxtLink
        to="/library"
        class="mt-6 inline-flex h-11 items-center rounded-pill bg-card px-5 text-sm font-bold text-text transition hover:bg-card-alt"
      >
        {{ t('common.library') }}
      </NuxtLink>
    </section>

    <template v-else-if="track">
      <UpNextPrompt
        :track-id="track.id"
        :recorded="false"
      />

      <div class="grid gap-6 lg:grid-cols-[minmax(0,380px)_minmax(0,1fr)] xl:grid-cols-[minmax(0,420px)_minmax(0,1fr)]">
        <!-- The poster: the cover is the card, everything about the song sits on it. -->
        <div class="flex flex-col gap-4 lg:sticky lg:top-24 lg:self-start">
          <section class="relative flex aspect-[4/5] flex-col justify-end overflow-hidden rounded-[24px] bg-surface-mid shadow-[var(--shadow-heavy)] lg:aspect-[3/4]">
            <img
              :src="`/api/tracks/${track.id}/cover?v=${track.updatedAt}`"
              :alt="t('trackCard.cover', { title: track.title })"
              class="absolute inset-0 size-full object-cover"
              :class="{ 'opacity-40': track.importState !== 'ready' }"
              width="512"
              height="512"
            >
            <div
              class="absolute inset-0 bg-gradient-to-b from-transparent from-30% to-black/85"
              aria-hidden="true"
            />
            <div
              v-if="track.importState === 'importing'"
              class="absolute inset-x-0 top-1/3 flex flex-col items-center gap-2 text-center text-white"
            >
              <Loader2 class="size-9 animate-spin text-accent" />
              <p class="text-sm font-bold">
                {{ track.job?.state === 'running' ? t('trackCard.importing', { progress: track.job.progress }) : t('trackCard.waiting') }}
              </p>
            </div>
            <div
              v-else-if="track.importState === 'failed'"
              class="absolute inset-x-0 top-1/3 flex justify-center"
            >
              <XCircle class="size-14 text-negative" />
            </div>

            <button
              type="button"
              class="absolute right-3 top-3 flex size-10 items-center justify-center rounded-full bg-black/50 text-white backdrop-blur transition hover:bg-black/75"
              :aria-label="t('track.editLabel')"
              :title="t('common.edit')"
              @click="editing = true"
            >
              <Pencil class="size-4" />
            </button>

            <div class="relative p-5 text-white sm:p-6">
              <span
                v-if="track.importState === 'ready' && backingLabel"
                class="mb-3 inline-flex items-center gap-1.5 rounded-pill bg-black/45 px-3 py-1 text-xs font-bold backdrop-blur"
              >
                <Layers class="size-3.5 text-accent" />
                {{ backingLabel }}
              </span>
              <h1 class="break-words text-4xl font-black leading-[0.95] tracking-tight sm:text-5xl">
                {{ track.title }}
              </h1>
              <p class="mt-2 text-sm text-white/80">
                <span>{{ track.artist ?? t('common.unknownArtist') }}</span>
                <span v-if="track.importState === 'ready'"> · {{ formatDuration(track.durationMs) }}</span>
              </p>
              <p class="mt-0.5 truncate text-xs text-white/60">
                {{ sourceLabel }}
              </p>

              <div
                v-if="track.importState === 'ready'"
                class="mt-5 flex flex-wrap items-center gap-2"
              >
                <NuxtLink
                  :to="`/tracks/${track.id}/sing`"
                  class="inline-flex h-12 items-center gap-2 rounded-pill bg-accent px-6 text-sm font-extrabold text-accent-ink shadow-glow transition hover:brightness-110"
                >
                  <Mic2 class="size-4" />
                  {{ t('common.sing') }}
                </NuxtLink>
                <button
                  type="button"
                  class="inline-flex h-12 items-center gap-2 rounded-pill bg-black/45 px-5 text-sm font-bold text-white backdrop-blur transition hover:bg-black/65 disabled:opacity-60"
                  :disabled="isCurrent && (playerState.loading || playerState.error !== null)"
                  @click="isCurrent ? player.toggle() : player.open(track).then(() => player.play())"
                >
                  <Loader2
                    v-if="isCurrent && playerState.loading"
                    class="size-4 animate-spin"
                  />
                  <Pause
                    v-else-if="isCurrent && playerState.playing"
                    class="size-4"
                    fill="currentColor"
                  />
                  <Play
                    v-else
                    class="size-4"
                    fill="currentColor"
                  />
                  {{ isCurrent && playerState.playing ? t('common.pause') : t('common.play') }}
                </button>
                <button
                  type="button"
                  class="flex size-12 items-center justify-center rounded-full bg-black/45 text-white backdrop-blur transition hover:bg-black/65"
                  :aria-label="t('common.addToQueue')"
                  :title="t('common.addToQueue')"
                  @click="askToQueue(track)"
                >
                  <ListPlus class="size-5" />
                </button>
              </div>
            </div>
          </section>

          <div
            v-if="track.importState === 'failed'"
            class="flex flex-col gap-3 rounded-[20px] bg-surface p-5"
          >
            <ErrorMessage :error="failure" />
            <YoutubeLinkRetry
              v-if="needsLink"
              :track-id="track.id"
              :title="track.title"
              @retried="refresh()"
            />
            <button
              v-else
              type="button"
              class="inline-flex h-11 items-center gap-2 self-start rounded-pill bg-card px-5 text-sm font-bold text-text transition hover:bg-card-alt disabled:opacity-60"
              :disabled="retrying"
              @click="retry"
            >
              <Loader2
                v-if="retrying"
                class="size-4 animate-spin"
              />
              {{ t('track.retryImport') }}
            </button>
          </div>
          <ErrorMessage
            v-if="isCurrent"
            :error="playerState.error"
          />
          <ErrorMessage :error="actionError" />
        </div>

        <!-- Everything that changes the sound, then the words, the Takes, and where they came from. -->
        <div
          v-if="track.importState === 'ready'"
          class="flex min-w-0 flex-col gap-4"
        >
          <AdjustmentsPanel
            v-if="adjustments"
            :adjustments="adjustments"
            @change="player.setAdjustments($event)"
            @reset="player.resetAdjustments()"
          >
            <template
              v-if="track.hasStems && stemLevels.levels.value"
              #faders
            >
              <StemLevelSliders
                vertical
                :levels="stemLevels.levels.value"
                :disabled="track.backingSource !== 'stems'"
                @change="stemLevels.set"
              />
            </template>
          </AdjustmentsPanel>
          <ErrorMessage
            v-if="isCurrent && playerState.saveError"
            :error="{
              message: t('track.adjustmentsNotSaved', { reason: playerState.saveError.message }),
              details: playerState.saveError.details,
            }"
          />
          <ErrorMessage :error="stemLevels.error.value" />

          <div class="grid items-start gap-4 2xl:grid-cols-2">
            <div class="flex min-w-0 flex-col gap-4">
              <LyricsPanel
                :track="track"
                @changed="track = $event"
              />
              <SongPanel
                :track="track"
                @confirmed="track = $event"
              />
            </div>
            <div class="flex min-w-0 flex-col gap-4">
              <TakesPanel
                :track="track"
                @changed="refresh()"
              />
              <StemsPanel
                :track="track"
                @changed="refresh()"
              />
            </div>
          </div>
        </div>

        <section
          v-else
          class="flex flex-col justify-center rounded-[24px] bg-surface p-8 text-text-muted lg:min-h-96"
        >
          <p class="text-lg font-bold text-text">
            {{ track.importState === 'importing' ? t('track.importingTitle') : t('track.failedTitle') }}
          </p>
          <p class="mt-2 max-w-md text-sm">
            {{ track.importState === 'importing' ? t('track.importingBody') : t('track.failedBody') }}
          </p>
        </section>
      </div>

      <TrackEditDialog
        :open="editing"
        :track="track"
        @saved="onEdited"
        @changed="refresh()"
        @cancel="editing = false"
      />
    </template>

    <ErrorMessage
      v-else-if="error"
      class="rounded-[12px] bg-surface p-3"
      :error="describeError(error, t)"
    />
  </main>
</template>
