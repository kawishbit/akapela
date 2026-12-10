<script setup lang="ts">
import { Loader2, Mic2, Pause, Play, Volume2, VolumeX } from 'lucide-vue-next'
import { effectivePitchSemitones } from '~~/shared/adjustments'
import { VOLUME_MAX, VOLUME_MIN } from '~/audio/volume'

/**
 * The floating player: a pill that appears once a Track is loaded, so a
 * Backing Track started on the Track page can be paused from Tonight or the
 * Library. Nothing is drawn while nothing is loaded; Stage keeps the screen
 * for the songs and the singers. Sits above the phone's tab bar.
 */
const { t, locale } = useI18n()
const player = usePlayer()
const state = player.state

/** Position shown while the thumb is being dragged, before the seek is committed. */
const scrubbing = ref<number | null>(null)
const shownMs = computed(() => scrubbing.value ?? state.value.positionMs)
const remainingMs = computed(() => Math.max(0, state.value.durationMs - shownMs.value))
const seekable = computed(() => state.value.track !== null && !state.value.loading && !state.value.error)

const adjustmentsLabel = computed(() => {
  const adjustments = state.value.adjustments
  return `${formatPitch(effectivePitchSemitones(adjustments), locale.value)} · ${formatTempo(adjustments.tempoPercent)}`
})

function onScrub(event: Event) {
  scrubbing.value = Number((event.target as HTMLInputElement).value)
}

function onSeek(event: Event) {
  const positionMs = Number((event.target as HTMLInputElement).value)
  scrubbing.value = null
  player.seek(positionMs)
}

const progress = computed(() => (state.value.durationMs ? Math.min(100, (shownMs.value / state.value.durationMs) * 100) : 0))

function onVolumeInput(event: Event) {
  player.setVolume(Number((event.target as HTMLInputElement).value))
}
</script>

<template>
  <footer
    v-if="state.track"
    class="pointer-events-none fixed inset-x-0 bottom-[calc(4rem+env(safe-area-inset-bottom))] z-20 px-2 pb-2 sm:bottom-0 sm:px-4 sm:pb-4"
    :aria-label="t('playerBar.label')"
  >
    <div class="pointer-events-auto relative mx-auto flex max-w-3xl items-center gap-3 overflow-hidden rounded-[18px] border border-border bg-surface/95 p-2 shadow-[var(--shadow-heavy)] backdrop-blur sm:rounded-pill sm:pr-3">
      <NuxtLink
        :to="`/tracks/${state.track.id}`"
        class="flex min-w-0 flex-1 items-center gap-3 rounded-pill outline-none focus-visible:ring-2 focus-visible:ring-text"
      >
        <img
          :src="`/api/tracks/${state.track.id}/cover?v=${state.track.coverVersion}`"
          :alt="t('trackCard.cover', { title: state.track.title })"
          class="size-11 shrink-0 rounded-[10px] bg-surface-mid object-cover sm:rounded-full"
          width="44"
          height="44"
        >
        <div class="min-w-0">
          <p class="truncate text-sm font-bold text-text">
            {{ state.track.title }}
          </p>
          <p
            v-if="state.error"
            class="truncate text-xs text-negative"
            :title="state.error.details ?? undefined"
          >
            {{ state.error.message }}
          </p>
          <p
            v-else
            class="truncate text-xs text-text-muted"
          >
            <span>{{ state.track.artist ?? t('common.unknownArtist') }}</span>
            <span aria-hidden="true"> · </span>
            <span :aria-label="t('playerBar.adjustments')">{{ adjustmentsLabel }}</span>
          </p>
        </div>
      </NuxtLink>

      <div class="hidden w-56 shrink-0 items-center gap-2 md:flex lg:w-72">
        <span class="w-10 text-right text-xs tabular-nums text-text-muted">{{ formatDuration(shownMs) }}</span>
        <input
          v-range-fill
          type="range"
          class="h-9 min-w-0 flex-1 cursor-pointer range-neon disabled:cursor-default"
          min="0"
          :max="Math.max(state.durationMs, 1)"
          step="100"
          :value="shownMs"
          :disabled="!seekable"
          :aria-label="t('audioPlayer.seek')"
          @input="onScrub"
          @change="onSeek"
        >
        <span class="w-10 text-xs tabular-nums text-text-muted">-{{ formatDuration(remainingMs) }}</span>
      </div>

      <div class="hidden shrink-0 items-center gap-1 lg:flex">
        <VolumeX
          v-if="state.volume <= VOLUME_MIN"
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
          class="h-9 w-20 cursor-pointer range-neon"
          :min="VOLUME_MIN"
          :max="VOLUME_MAX"
          step="0.01"
          :value="state.volume"
          :aria-label="t('playerBar.volume')"
          :aria-valuetext="formatGain(state.volume)"
          @input="onVolumeInput"
        >
      </div>

      <NuxtLink
        :to="`/tracks/${state.track.id}/sing`"
        class="flex size-11 shrink-0 items-center justify-center rounded-full text-text-muted transition hover:bg-surface-mid hover:text-text"
        :aria-label="t('common.sing')"
        :title="t('common.sing')"
      >
        <Mic2 class="size-5" />
      </NuxtLink>

      <button
        type="button"
        class="flex size-11 shrink-0 items-center justify-center rounded-full bg-accent text-accent-ink shadow-glow transition hover:brightness-110 disabled:bg-surface-mid disabled:text-text-muted disabled:shadow-none"
        :disabled="!seekable"
        :aria-label="state.playing ? t('common.pause') : t('common.play')"
        @click="player.toggle()"
      >
        <Loader2
          v-if="state.loading"
          class="size-5 animate-spin"
        />
        <Pause
          v-else-if="state.playing"
          class="size-5"
          fill="currentColor"
        />
        <Play
          v-else
          class="size-5 translate-x-px"
          fill="currentColor"
        />
      </button>

      <!-- Where the song is, on a phone, where the seek bar does not fit. -->
      <span
        class="absolute inset-x-3 bottom-0 h-0.5 rounded-pill bg-neon md:hidden"
        :style="{ width: `calc((100% - 1.5rem) * ${progress / 100})` }"
        aria-hidden="true"
      />
    </div>
  </footer>
</template>
