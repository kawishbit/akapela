<script setup lang="ts">
import { ChevronDown, Loader2, Pause, Play, Volume2, VolumeX } from 'lucide-vue-next'
import { effectivePitchSemitones } from '~~/shared/adjustments'
import { VOLUME_MAX, VOLUME_MIN } from '~/audio/volume'
import type { ErrorText } from '~/utils/errors'

// The Lyrics fill the screen here; the persistent player bar would only steal
// room from them, so this page carries its own transport.
// Nothing interrupts a Take: an Update waits until the singer leaves this page.
definePageMeta({ playerBar: false, immersive: true, updatePrompt: false })

const SAVE_DEBOUNCE_MS = 400

const { t, locale } = useI18n()
const route = useRoute()
const id = computed(() => String(route.params.id))
const player = usePlayer()
// The page fills the viewport in a browser tab. Under Akapela's own title bar
// — the Desktop App, or the installed PWA — it fills only the space below the
// bar instead (`app.vue` makes that space its positioning box): the bar is a
// row of the page rather than something floating over it, so pinned to the
// whole window this header would sit under the bar.
const { shown: hasTitleBar } = useTitleBar()
const playerState = player.state

const { track, notFound, refresh } = useTrackDetail(id)

const recorder = useTakeRecorder(id)
onBeforeUnmount(() => recorder.destroy())

// Sung from the Queue (`?entry=`): the singer's name shows beside the title,
// and the entry is used up when this visit ends. Either way, how the visit
// ended is what decides where Up next is offered.
const entryId = computed(() => (typeof route.query.entry === 'string' ? route.query.entry : null))
const turn = useQueueTurn(id, entryId)
let recordedATake = false
onBeforeUnmount(() => turn.end(recordedATake))
// A saved Take lands on its Review screen (ticket 08) rather than staying here.
// The Take page reads the Track through the same cached `track-<id>` entry
// this page does — refreshing it first (rather than letting the Take page's
// own `useTrackDetail` reuse whatever this page already fetched, which is
// from before this Take existed) is what keeps a fast redirect from landing
// on a "Take not found" screen for a Take that has, in fact, been saved.
watch(() => recorder.state.value.savedTake, async (take) => {
  if (!take) return
  recordedATake = true
  await refresh()
  navigateTo(`/tracks/${id.value}/takes/${take.id}`)
})
/** The regular transport drives the same play/pause the recorder does; hide it while that is in the recorder's hands. */
const transportAvailable = computed(() =>
  recorder.state.value.phase !== 'counting-down' && recorder.state.value.phase !== 'recording')

onMounted(() => {
  watch(track, (value) => {
    if (value?.importState === 'ready') player.open(value)
  }, { immediate: true })
})

const isCurrent = computed(() => playerState.value.track?.id === id.value)
const positionMs = computed(() => (isCurrent.value ? playerState.value.positionMs : 0))
const durationMs = computed(() => track.value?.durationMs ?? playerState.value.durationMs)
const adjustments = computed(() => (isCurrent.value ? playerState.value.adjustments : track.value?.adjustments) ?? null)

/**
 * Which of the Track's audio files is playing. The player's own while it holds
 * this Track, because a switch is a reload and until it lands the singer is
 * still hearing the other one.
 */
const backingSource = computed(() =>
  isCurrent.value ? playerState.value.backingSource : track.value?.backingSource)
const stemLevels = computed(() => (isCurrent.value ? playerState.value.stemLevels : track.value?.stemLevels) ?? null)

/** "Stems" alone at no Guide Vocal, which is what Stems always were; otherwise how much of it there is. */
const backingSourceLabel = computed(() => {
  if (!backingSource.value) return null
  if (backingSource.value === 'stems' && stemLevels.value && stemLevels.value.guideVocal > 0) {
    return t('stemLevels.summary', { level: formatStemLevel(stemLevels.value.guideVocal) })
  }
  return t(`backingSources.${backingSource.value}`)
})

// The confirmed Song reads better than a video title, but a name the singer
// typed themselves is the one they chose to see.
const songLabel = computed(() => {
  const current = track.value
  if (!current) return ''
  if (current.titleEdited || current.artistEdited) {
    return current.artist ? `${current.artist} · ${current.title}` : current.title
  }
  return current.songTitle ? `${current.songArtist} · ${current.songTitle}` : current.title
})

/** Where the words on screen came from, so a singer knows what to change if they are wrong. */
const lyricsLabel = computed(() => {
  const lyrics = track.value?.lyrics
  if (!lyrics) return null
  const provider = t(`lyricsProviders.${lyrics.provider}`)
  return lyrics.kind === 'synced' ? t('sing.lyricsSynced', { provider }) : t('sing.lyricsPlain', { provider })
})

// The Lyrics Offset moves under the singer's thumb and is saved once the
// nudging stops, so a run of taps is one request.
const offsetMs = ref(0)
watch(track, value => (offsetMs.value = value?.lyricsOffsetMs ?? 0), { immediate: true })

const saveError = ref<ErrorText | null>(null)
let pendingSave: { timer: ReturnType<typeof setTimeout>, run: () => void } | undefined

function setOffset(next: number) {
  offsetMs.value = next
  if (pendingSave) clearTimeout(pendingSave.timer)
  const run = () => {
    pendingSave = undefined
    $fetch(`/api/tracks/${id.value}/lyrics-offset`, {
      method: 'PUT',
      body: { offsetMs: next },
      keepalive: true,
    })
      .then(() => {
        if (track.value) track.value.lyricsOffsetMs = next
        saveError.value = null
      })
      .catch((error) => {
        saveError.value = describeError(error, t)
      })
  }
  pendingSave = { timer: setTimeout(run, SAVE_DEBOUNCE_MS), run }
}

/** A nudge made just before leaving still counts, the way Adjustments do. */
function flushSave() {
  if (!pendingSave) return
  clearTimeout(pendingSave.timer)
  pendingSave.run()
}

onMounted(() => window.addEventListener('pagehide', flushSave))
onBeforeUnmount(() => {
  window.removeEventListener('pagehide', flushSave)
  flushSave()
})

/** Position shown while the thumb is being dragged, before the seek is committed. */
const scrubbing = ref<number | null>(null)
const shownMs = computed(() => scrubbing.value ?? positionMs.value)

function onScrub(event: Event) {
  scrubbing.value = Number((event.target as HTMLInputElement).value)
}

function onSeek(event: Event) {
  scrubbing.value = null
  player.seek(Number((event.target as HTMLInputElement).value))
}

function onVolumeInput(event: Event) {
  player.setVolume(Number((event.target as HTMLInputElement).value))
}

/**
 * Who sings after this, so the room can see it coming: the first entry in the
 * Queue that is not the one being sung now.
 */
const { entries: queueEntries } = useQueue()
const nextEntry = computed(() => queueEntries.value.find(entry => entry.id !== turn.entry.value?.id) ?? null)

/** The banner: the singer's name when the Queue said who, otherwise the song. */
const singerName = computed(() => turn.entry.value?.singerName ?? null)

useHead(() => ({ title: track.value ? t('app.pageTitle', { page: t('sing.pageTitle', { title: track.value.title }) }) : 'Akapela' }))
</script>

<template>
  <main
    class="inset-0 flex flex-col overflow-hidden bg-ground"
    :class="hasTitleBar ? 'absolute' : 'fixed'"
  >
    <!-- The cover art is the only colour on the page (DESIGN.md §1). -->
    <div
      v-if="track"
      class="pointer-events-none absolute inset-0"
      aria-hidden="true"
    >
      <img
        :src="`/api/tracks/${track.id}/cover?v=${track.updatedAt}`"
        alt=""
        class="size-full scale-125 object-cover opacity-45 blur-3xl"
      >
      <div class="absolute inset-0 bg-gradient-to-b from-ground/55 via-ground/75 to-ground" />
    </div>

    <header class="relative z-10 flex items-center gap-3 px-4 pt-4 sm:gap-4 sm:px-6 sm:pt-6">
      <NuxtLink
        :to="`/tracks/${id}`"
        class="flex size-11 shrink-0 items-center justify-center rounded-full bg-card/70 text-text backdrop-blur transition hover:bg-card"
        :aria-label="t('sing.back')"
      >
        <ChevronDown class="size-6" />
      </NuxtLink>
      <SingerAvatar
        v-if="singerName"
        :name="singerName"
        :size="44"
        class="hidden sm:flex"
      />
      <div class="min-w-0 flex-1">
        <p class="truncate text-lg font-black tracking-tight text-text sm:text-2xl">
          {{ singerName ? t('sing.isSinging', { name: singerName }) : songLabel }}
        </p>
        <p class="truncate text-xs text-text-muted sm:text-sm">
          <template v-if="singerName">
            {{ songLabel }}<template v-if="adjustments"> · </template>
          </template>
          <template v-if="adjustments">
            {{ formatPitch(effectivePitchSemitones(adjustments), locale) }} · {{ formatTempo(adjustments.tempoPercent) }}
          </template>
          <template v-if="backingSourceLabel"> · {{ backingSourceLabel }}</template>
          <template v-if="lyricsLabel"> · {{ lyricsLabel }}</template>
        </p>
      </div>
      <p
        v-if="nextEntry"
        class="hidden max-w-xs shrink-0 items-center gap-2.5 rounded-pill bg-card/70 py-1.5 pl-1.5 pr-4 text-sm backdrop-blur md:flex"
      >
        <SingerAvatar
          :name="nextEntry.singerName"
          :size="30"
        />
        <span class="min-w-0 truncate">
          <span class="text-text-muted">{{ t('sing.next') }}</span>
          <b class="font-extrabold">{{ nextEntry.singerName ?? nextEntry.track.title }}</b>
          <span
            v-if="nextEntry.singerName"
            class="text-text-muted"
          > · {{ nextEntry.track.title }}</span>
        </span>
      </p>
    </header>

    <div class="relative z-10 min-h-0 flex-1">
      <LyricsView
        v-if="track?.lyrics"
        :kind="track.lyrics.kind"
        :lines="track.lyrics.lines"
        :position-ms="positionMs"
        :duration-ms="durationMs"
        :offset-ms="offsetMs"
        @seek="player.seek($event)"
      />
      <div
        v-else
        class="flex h-full flex-col items-center justify-center px-6 text-center"
      >
        <h1 class="text-3xl font-black tracking-tight">
          {{ notFound ? t('track.notFound') : t('sing.noLyrics') }}
        </h1>
        <p class="mt-2 max-w-sm text-sm text-text-muted">
          <template v-if="notFound">
            {{ t('track.notFoundBody') }}
          </template>
          <template v-else-if="track?.songTitle">
            {{ t('sing.noWords', {
              provider: t(`lyricsProviders.${track.lyricsProvider}`),
              song: `${track.songArtist} · ${track.songTitle}`,
            }) }}
          </template>
          <template v-else>
            {{ t('sing.noSong') }}
          </template>
        </p>
        <NuxtLink
          :to="`/tracks/${id}`"
          class="mt-6 inline-flex h-12 items-center rounded-pill bg-card px-6 text-sm font-bold text-text transition hover:bg-card-alt"
        >
          {{ t('sing.openTrack') }}
        </NuxtLink>
      </div>
    </div>

    <footer
      class="relative z-10 flex flex-col items-center gap-3 px-4 pt-3 sm:px-6"
      style="padding-bottom: calc(max(0.5rem, env(safe-area-inset-bottom)) + 1.25rem)"
    >
      <ErrorMessage
        v-if="saveError"
        class="text-xs"
        :error="{ message: t('sing.offsetNotSaved', { reason: saveError.message }), details: saveError.details }"
      />

      <div
        v-if="track?.importState === 'ready' && transportAvailable"
        class="flex w-full max-w-3xl items-center gap-3"
      >
        <span class="w-12 text-right text-xs tabular-nums text-text-muted">{{ formatDuration(shownMs) }}</span>
        <input
          v-range-fill
          type="range"
          class="h-10 min-w-0 flex-1 cursor-pointer range-neon disabled:cursor-default"
          min="0"
          :max="Math.max(durationMs, 1)"
          step="100"
          :value="shownMs"
          :disabled="!isCurrent || playerState.loading || playerState.error !== null"
          :aria-label="t('audioPlayer.seek')"
          @input="onScrub"
          @change="onSeek"
        >
        <span class="w-12 text-xs tabular-nums text-text-muted">-{{ formatDuration(Math.max(0, durationMs - shownMs)) }}</span>
      </div>

      <ErrorMessage
        v-if="isCurrent"
        :error="playerState.error"
      />

      <!-- On a phone the offset gets its own row; beside the record button there is no room. -->
      <div
        v-if="track?.lyrics && transportAvailable"
        class="sm:hidden"
      >
        <LyricsOffsetControl
          :offset-ms="offsetMs"
          @change="setOffset"
        />
      </div>

      <RecordControl
        v-if="track?.importState === 'ready'"
        :recorder="recorder"
      >
        <template #before>
          <div
            v-if="transportAvailable"
            class="flex items-center gap-3 sm:gap-5"
          >
            <!-- Volume: a speaker that opens a slider on wide screens, just the slider's job on a phone. -->
            <div class="hidden items-center gap-2 sm:flex">
              <VolumeX
                v-if="playerState.volume <= VOLUME_MIN"
                class="size-4 shrink-0 text-text-muted"
                aria-hidden="true"
              />
              <Volume2
                v-else
                class="size-4 shrink-0 text-text-muted"
                aria-hidden="true"
              />
              <input
                v-range-fill
                type="range"
                class="h-10 w-24 cursor-pointer range-neon"
                :min="VOLUME_MIN"
                :max="VOLUME_MAX"
                step="0.01"
                :value="playerState.volume"
                :aria-label="t('playerBar.volume')"
                :aria-valuetext="formatGain(playerState.volume)"
                @input="onVolumeInput"
              >
            </div>
            <button
              type="button"
              class="flex size-14 shrink-0 items-center justify-center rounded-full bg-accent text-accent-ink shadow-glow transition hover:brightness-110 disabled:bg-card disabled:text-text-muted disabled:shadow-none sm:size-16"
              :disabled="!isCurrent || playerState.error !== null"
              :aria-label="playerState.playing ? t('common.pause') : t('common.play')"
              @click="player.toggle()"
            >
              <Loader2
                v-if="playerState.loading"
                class="size-6 animate-spin"
              />
              <Pause
                v-else-if="playerState.playing"
                class="size-6"
                fill="currentColor"
              />
              <Play
                v-else
                class="size-6 translate-x-px"
                fill="currentColor"
              />
            </button>
          </div>
        </template>
        <template #after>
          <div
            v-if="track?.lyrics && transportAvailable"
            class="hidden sm:block"
          >
            <LyricsOffsetControl
              :offset-ms="offsetMs"
              @change="setOffset"
            />
          </div>
        </template>
      </RecordControl>

      <!-- Live while playing and while recording: fading the Guide Vocal out
           mid-song is a real use. The Take keeps the levels it started at. -->
      <details
        v-if="isCurrent && backingSource === 'stems' && stemLevels"
        class="group w-full max-w-md"
      >
        <summary class="flex h-10 cursor-pointer list-none items-center justify-center gap-2 text-xs font-bold text-text-muted transition hover:text-text [&::-webkit-details-marker]:hidden">
          {{ t('stemLevels.heading') }}
          <ChevronDown class="size-4 transition-transform group-open:rotate-180" />
        </summary>
        <StemLevelSliders
          class="mt-2"
          :levels="stemLevels"
          @change="player.setStemLevels($event)"
        />
      </details>
    </footer>
  </main>
</template>
