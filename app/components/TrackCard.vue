<script setup lang="ts">
import { AudioLines, Loader2, Pencil, Plus, RotateCcw, Trash2, XCircle } from 'lucide-vue-next'
import type { TrackWithJob } from '~~/server/lib/tracks'

/**
 * A Track as a poster: the cover fills the card, the title sits on it, and the
 * one thing most people want from a Library at a party, adding it to the
 * Queue, is the button always showing. Status rides on the cover; editing
 * and deleting wait for a hover.
 */
const props = defineProps<{ track: TrackWithJob }>()
const emit = defineEmits<{ edit: [], delete: [], retry: [], retried: [] }>()

const { t } = useI18n()
const { progress, importLabel, failure, needsLink } = useTrackStatus(() => props.track)

// A separating Track can be queued; its entry says how far along it is. One
// still importing cannot be sung at all.
const { ask: askToQueue } = useAddToQueue()
</script>

<template>
  <article
    class="group relative flex flex-col gap-2"
    :aria-busy="track.importState === 'importing'"
  >
    <div class="relative aspect-square overflow-hidden rounded-[16px] bg-surface-mid shadow-[var(--shadow-medium)]">
      <img
        :src="`/api/tracks/${track.id}/cover?v=${track.updatedAt}`"
        :alt="t('trackCard.cover', { title: track.title })"
        class="size-full object-cover transition duration-300 group-hover:scale-[1.03]"
        :class="{ 'opacity-40': track.importState !== 'ready' }"
        loading="lazy"
        width="512"
        height="512"
      >
      <NuxtLink
        :to="`/tracks/${track.id}`"
        class="absolute inset-0 flex flex-col justify-end rounded-[16px] bg-gradient-to-b from-transparent from-45% to-black/85 p-3 text-white [text-shadow:0_1px_3px_rgb(0_0_0/0.6)] outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-text"
        :aria-label="t('trackCard.open', { title: track.title })"
      >
        <span
          class="block truncate text-[15px] font-extrabold leading-tight"
          :title="track.title"
        >{{ track.title }}</span>
        <span class="block truncate text-xs text-white/75">
          {{ track.artist ?? t('common.unknownArtist') }}<template v-if="track.importState === 'ready'"> · {{ formatDuration(track.durationMs) }}</template>
        </span>
      </NuxtLink>

      <!-- Importing: the progress, which is its own way in to this import's row on the Jobs page. -->
      <NuxtLink
        v-if="track.importState === 'importing'"
        :to="jobLink(track.job?.id)"
        class="absolute inset-x-3 top-3 flex flex-col gap-2 rounded-[10px] bg-black/70 p-2.5 text-white outline-none backdrop-blur hover:bg-black/85 focus-visible:ring-2 focus-visible:ring-text"
        :aria-label="t('trackCard.importOnJobs', { status: importLabel })"
      >
        <span class="flex items-center gap-1.5 text-xs font-bold">
          <Loader2 class="size-3.5 animate-spin text-accent" />
          {{ importLabel }}
        </span>
        <span
          class="block h-1 w-full overflow-hidden rounded-pill bg-white/20"
          role="progressbar"
          :aria-valuenow="progress"
          aria-valuemin="0"
          aria-valuemax="100"
        >
          <span
            class="block h-full rounded-pill bg-neon transition-[width] duration-500"
            :style="{ width: `${progress}%` }"
          />
        </span>
      </NuxtLink>
      <NuxtLink
        v-else-if="track.separationState === 'separating'"
        :to="jobLink(track.separationJobId)"
        class="absolute left-3 top-3 inline-flex items-center gap-1.5 rounded-pill bg-black/70 px-3 py-1.5 text-xs font-bold text-white outline-none backdrop-blur hover:bg-black/85 focus-visible:ring-2 focus-visible:ring-text"
        :aria-label="t('trackCard.separatingOnJobs', { title: track.title })"
      >
        <AudioLines class="size-3.5 text-accent" />
        {{ t('trackCard.separating') }}
      </NuxtLink>
      <span
        v-else-if="track.importState === 'failed'"
        class="pointer-events-none absolute left-3 top-3 inline-flex items-center gap-1.5 rounded-pill bg-black/70 px-3 py-1.5 text-xs font-bold text-white backdrop-blur"
      >
        <XCircle class="size-3.5 text-negative" />
        {{ t('trackCard.failed') }}
      </span>

      <!-- One row of actions, so they close up when a Track cannot be queued yet. -->
      <div class="pointer-events-none absolute right-2.5 top-2.5 flex gap-1.5">
        <button
          type="button"
          class="pointer-events-auto flex size-9 items-center justify-center rounded-full bg-black/60 text-white backdrop-blur transition hover:bg-black/80 focus-visible:opacity-100 sm:opacity-0 sm:group-hover:opacity-100"
          :aria-label="t('trackCard.edit', { title: track.title })"
          :title="t('trackCard.editShort')"
          @click="emit('edit')"
        >
          <Pencil class="size-4" />
        </button>
        <button
          type="button"
          class="pointer-events-auto flex size-9 items-center justify-center rounded-full bg-black/60 text-white backdrop-blur transition hover:text-negative focus-visible:opacity-100 sm:opacity-0 sm:group-hover:opacity-100"
          :aria-label="t('trackCard.delete', { title: track.title })"
          @click="emit('delete')"
        >
          <Trash2 class="size-4" />
        </button>
        <button
          v-if="track.importState === 'ready'"
          type="button"
          class="pointer-events-auto flex size-9 items-center justify-center rounded-full bg-accent text-accent-ink shadow-glow transition hover:brightness-110"
          :aria-label="t('trackCard.addToQueue', { title: track.title })"
          :title="t('trackCard.addToQueueShort')"
          @click="askToQueue(track)"
        >
          <Plus class="size-4" />
        </button>
      </div>
    </div>

    <div
      v-if="track.importState === 'failed'"
      class="flex flex-col gap-2"
    >
      <p
        class="line-clamp-3 text-xs text-negative"
        :title="failure?.details ?? undefined"
      >
        {{ failure?.message }}
      </p>
      <YoutubeLinkRetry
        v-if="needsLink"
        :track-id="track.id"
        :title="track.title"
        compact
        @retried="emit('retried')"
      />
      <button
        v-else
        type="button"
        class="inline-flex items-center justify-center gap-2 self-start rounded-pill bg-surface-mid px-4 py-2 text-sm font-bold text-text transition hover:bg-card"
        @click="emit('retry')"
      >
        <RotateCcw class="size-3.5" />
        {{ t('common.retry') }}
      </button>
    </div>
  </article>
</template>
