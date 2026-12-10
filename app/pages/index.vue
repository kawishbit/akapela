<script setup lang="ts">
import { ArrowRight, Download, Layers, Loader2, Mic2, SkipForward, Type } from 'lucide-vue-next'
import type { TrackWithJob } from '~~/server/lib/tracks'
import type { ErrorText } from '~/utils/errors'

/**
 * Tonight: the home screen, and what is on the TV at a party. Who is up now
 * is the biggest thing on it, who is next sits beside them in the order they
 * will sing, and the Library waits underneath as a row of posters to pick
 * from. Before there is anything to sing it is where the first song comes in.
 */
const { t } = useI18n()

useHead(() => ({ title: t('app.pageTitle', { page: t('nav.tonight') }) }))

const { entries, loaded, error: queueError, count, remove, clear, playNext, rename } = useQueue({ poll: true })
const { tracks, loading: libraryLoading, remove: removeTrack, retry, refresh } = useLibrary()
const { sing } = useSingEntry()

const upNow = computed(() => entries.value[0] ?? null)
const waiting = computed(() => entries.value.slice(1))

const nextList = useTemplateRef<HTMLOListElement>('nextList')
const { busyId, actionError, draggingId, act, onKeyboardMove, onDragStart } = useQueueReorder(nextList, 1)

/** Before the first import, the stage is where the first song comes in. */
const firstRun = computed(() => !libraryLoading.value && tracks.value.length === 0)

/** A row of posters: what is ready first, so the shelf offers songs that can be sung. */
const SHELF_SIZE = 12
const shelf = computed(() => [...tracks.value]
  .sort((a, b) => Number(b.importState === 'ready') - Number(a.importState === 'ready'))
  .slice(0, SHELF_SIZE))

const confirmingClear = ref(false)
const clearing = ref(false)
const pageError = ref<ErrorText | null>(null)

async function onClear() {
  clearing.value = true
  pageError.value = null
  try {
    await clear()
    confirmingClear.value = false
  }
  catch (failure) {
    pageError.value = describeError(failure, t)
  }
  finally {
    clearing.value = false
  }
}

// Deleting and editing from the shelf behave exactly as they do in the Library.
const pendingDelete = ref<TrackWithJob | null>(null)
const deleting = ref(false)
async function confirmDelete() {
  if (!pendingDelete.value) return
  deleting.value = true
  pageError.value = null
  try {
    await removeTrack(pendingDelete.value)
    pendingDelete.value = null
  }
  catch (failure) {
    pageError.value = describeError(failure, t)
  }
  finally {
    deleting.value = false
  }
}
const deleteMessage = computed(() => {
  const track = pendingDelete.value
  if (!track) return ''
  const queued = entries.value.filter(entry => entry.trackId === track.id).length
  return queued
    ? t('library.deleteMessageQueued', { title: track.title, count: queued }, queued)
    : t('library.deleteMessage', { title: track.title })
})
const editingId = ref<string | null>(null)
const editing = computed(() => (editingId.value ? tracks.value.find(track => track.id === editingId.value) ?? null : null))
async function onEdited() {
  editingId.value = null
  await refresh()
}
async function onRetry(track: TrackWithJob) {
  pageError.value = null
  try {
    await retry(track)
  }
  catch (failure) {
    pageError.value = describeError(failure, t)
  }
}

const steps = computed(() => [
  { icon: Download, title: t('tonight.steps.import.title'), body: t('tonight.steps.import.body') },
  { icon: Layers, title: t('tonight.steps.separate.title'), body: t('tonight.steps.separate.body') },
  { icon: Type, title: t('tonight.steps.lyrics.title'), body: t('tonight.steps.lyrics.body') },
  { icon: Mic2, title: t('tonight.steps.sing.title'), body: t('tonight.steps.sing.body') },
])
</script>

<template>
  <main class="mx-auto max-w-7xl px-4 pb-44 pt-2 sm:px-6 sm:pb-32 sm:pt-4">
    <h1 class="sr-only">
      {{ t('nav.tonight') }}
    </h1>

    <!-- Before the first song: bring one in. -->
    <section
      v-if="firstRun"
      class="relative grid grid-cols-1 overflow-hidden rounded-[24px] bg-surface lg:grid-cols-[minmax(0,1fr)_380px]"
    >
      <div
        class="pointer-events-none absolute inset-0 bg-[radial-gradient(ellipse_at_20%_10%,color-mix(in_srgb,var(--color-violet)_38%,transparent),transparent_60%),radial-gradient(ellipse_at_80%_100%,color-mix(in_srgb,var(--color-accent)_22%,transparent),transparent_55%)]"
        aria-hidden="true"
      />
      <div class="relative flex flex-col justify-center p-6 sm:p-10">
        <h2 class="text-4xl font-black leading-none tracking-tight sm:text-6xl">
          {{ t('tonight.firstTitle') }}
        </h2>
        <p class="mb-7 mt-4 max-w-xl text-base text-text-muted sm:text-lg">
          {{ t('tonight.firstBody') }}
        </p>
        <ImportForm class="max-w-2xl" />
      </div>
      <aside class="relative flex flex-col justify-center gap-5 bg-ground/45 p-6 backdrop-blur sm:p-8">
        <h3 class="text-sm font-extrabold text-text-muted">
          {{ t('tonight.howTitle') }}
        </h3>
        <ol class="flex flex-col gap-5">
          <li
            v-for="step in steps"
            :key="step.title"
            class="flex items-center gap-4"
          >
            <span class="flex size-11 shrink-0 items-center justify-center rounded-full bg-card text-accent-text">
              <component
                :is="step.icon"
                class="size-5"
              />
            </span>
            <span class="min-w-0">
              <span class="block font-bold">{{ step.title }}</span>
              <span class="block text-sm text-text-muted">{{ step.body }}</span>
            </span>
          </li>
        </ol>
      </aside>
    </section>

    <!-- The stage: who is up now, and who is next. -->
    <section
      v-else
      class="relative grid grid-cols-1 overflow-hidden rounded-[24px] bg-surface lg:min-h-[380px] lg:grid-cols-[minmax(0,1fr)_380px]"
      :aria-label="t('tonight.stage')"
    >
      <div
        class="pointer-events-none absolute inset-0 overflow-hidden"
        aria-hidden="true"
      >
        <img
          v-if="upNow"
          :src="`/api/tracks/${upNow.track.id}/cover?v=${upNow.track.updatedAt}`"
          alt=""
          class="size-full scale-125 object-cover opacity-50 blur-3xl"
        >
        <div
          v-else
          class="size-full bg-[radial-gradient(ellipse_at_20%_10%,color-mix(in_srgb,var(--color-violet)_32%,transparent),transparent_60%)]"
        />
        <div class="absolute inset-0 bg-gradient-to-r from-surface/30 to-surface/80" />
      </div>

      <div class="relative flex min-w-0 flex-col p-6 sm:p-9">
        <template v-if="upNow">
          <p class="flex items-center gap-2.5 text-sm font-extrabold text-accent-text">
            <SingerAvatar
              :name="upNow.singerName"
              :size="28"
            />
            {{ t('tonight.upNow') }}
          </p>
          <h2
            class="mt-6 break-words text-6xl font-black leading-[0.95] tracking-[-0.045em] sm:text-8xl lg:mt-auto"
            :title="upNow.singerName ?? upNow.track.title"
          >
            {{ upNow.singerName ?? upNow.track.title }}
          </h2>
          <div class="mt-4 flex min-w-0 items-center gap-3">
            <img
              :src="`/api/tracks/${upNow.track.id}/cover?v=${upNow.track.updatedAt}`"
              alt=""
              class="size-11 shrink-0 rounded-[8px] bg-surface-mid object-cover"
              width="44"
              height="44"
            >
            <p class="min-w-0 text-base text-text-muted sm:text-lg">
              <NuxtLink
                v-if="upNow.singerName"
                :to="`/tracks/${upNow.track.id}`"
                class="font-bold text-text hover:underline"
              >{{ upNow.track.title }}</NuxtLink>
              <span v-if="upNow.singerName && upNow.track.artist"> · </span>
              <span>{{ upNow.track.artist ?? (upNow.singerName ? '' : t('common.unknownArtist')) }}</span>
            </p>
          </div>
          <p
            v-if="upNow.track.separationState === 'separating'"
            class="mt-3 flex items-center gap-1.5 text-sm font-bold text-text-muted"
          >
            <Loader2 class="size-4 animate-spin text-accent-text" />
            {{ t('queueRow.separating', { progress: upNow.track.separationProgress ?? 0 }) }}
          </p>
          <div class="mt-7 flex flex-wrap gap-3">
            <button
              type="button"
              class="inline-flex h-14 items-center gap-2.5 rounded-pill bg-accent px-7 text-base font-extrabold text-accent-ink shadow-glow transition hover:brightness-110 disabled:opacity-60"
              :disabled="busyId === upNow.id"
              @click="sing(upNow)"
            >
              <Mic2 class="size-5" />
              {{ t('tonight.startSinging') }}
            </button>
            <button
              type="button"
              class="inline-flex h-14 items-center gap-2 rounded-pill bg-card/80 px-6 text-base font-bold text-text backdrop-blur transition hover:bg-card-alt disabled:opacity-60"
              :disabled="busyId === upNow.id"
              :aria-label="t('tonight.skipLabel', { name: upNow.singerName ?? upNow.track.title })"
              @click="act(upNow, () => remove(upNow!))"
            >
              <SkipForward
                class="size-4"
                fill="currentColor"
              />
              {{ t('tonight.skip') }}
            </button>
          </div>
        </template>

        <template v-else-if="loaded">
          <h2 class="text-5xl font-black leading-none tracking-tight sm:text-7xl lg:mt-auto">
            {{ t('tonight.nobodyTitle') }}
          </h2>
          <p class="mt-4 max-w-lg text-base text-text-muted sm:text-lg">
            {{ t('tonight.nobodyBody') }}
          </p>
        </template>

        <div
          v-else
          class="flex items-center gap-2 text-sm text-text-muted lg:mt-auto"
        >
          <Loader2 class="size-4 animate-spin" />
          {{ t('queue.loading') }}
        </div>
      </div>

      <aside
        class="relative flex flex-col gap-2 border-t border-border/60 bg-ground/45 p-4 backdrop-blur sm:p-5 lg:border-l lg:border-t-0"
        :aria-label="t('queue.listLabel')"
      >
        <div class="flex items-center justify-between gap-3 px-1.5">
          <h2 class="text-sm font-extrabold text-text-muted">
            {{ t('tonight.nextUp') }}
          </h2>
          <div class="flex items-center gap-2 text-sm text-text-muted">
            <span v-if="waiting.length">{{ t('queue.waiting', { count: waiting.length }, waiting.length) }}</span>
            <button
              v-if="count > 0"
              type="button"
              class="rounded-pill px-2 py-1 text-xs font-bold text-text-muted transition hover:bg-card hover:text-text"
              @click="confirmingClear = true"
            >
              {{ t('queue.clear') }}
            </button>
          </div>
        </div>

        <ol
          v-if="waiting.length"
          ref="nextList"
          class="flex flex-col gap-0.5"
        >
          <QueueRow
            v-for="(entry, index) in waiting"
            :key="entry.id"
            :entry="entry"
            :index="index + 1"
            :count="count"
            :busy="busyId === entry.id"
            :dragging="draggingId === entry.id"
            @remove="act(entry, () => remove(entry))"
            @play-next="act(entry, () => playNext(entry))"
            @rename="name => act(entry, () => rename(entry, name))"
            @move="to => onKeyboardMove(entry, to)"
            @drag-start="event => onDragStart(entry, event)"
            @sing="sing(entry)"
          />
        </ol>
        <p
          v-else-if="loaded && upNow"
          class="px-1.5 py-3 text-sm text-text-muted"
        >
          {{ t('tonight.nobodyNext') }}
        </p>

        <QueueAddSong
          v-if="!firstRun"
          class="mt-auto pt-2"
        />
      </aside>
    </section>

    <ErrorMessage
      class="mt-4 rounded-[12px] bg-surface p-3"
      :error="pageError ?? actionError ?? queueError"
    />

    <!-- The Library, as a row of posters to pick from. -->
    <section
      class="mt-8"
      :aria-labelledby="'pick-a-song'"
    >
      <div class="mb-4 flex items-baseline justify-between gap-4">
        <h2
          id="pick-a-song"
          class="text-2xl font-extrabold tracking-tight"
        >
          {{ t('tonight.pickASong') }}
        </h2>
        <NuxtLink
          v-if="tracks.length"
          to="/library"
          class="inline-flex items-center gap-1.5 text-sm font-bold text-text-muted transition hover:text-text"
        >
          {{ t('tonight.seeAll', { count: tracks.length }, tracks.length) }}
          <ArrowRight class="size-4" />
        </NuxtLink>
        <span
          v-else-if="firstRun"
          class="text-sm text-text-muted"
        >{{ t('tonight.slotsHint') }}</span>
      </div>

      <div
        v-if="firstRun"
        class="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-6"
        aria-hidden="true"
      >
        <span
          v-for="slot in 6"
          :key="slot"
          class="aspect-square rounded-[16px] border-[1.5px] border-dashed border-border-light/60"
          :class="{ 'hidden lg:block': slot > 4 }"
        />
      </div>
      <div
        v-else
        class="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-6"
      >
        <TrackCard
          v-for="track in shelf"
          :key="track.id"
          :track="track"
          @edit="editingId = track.id"
          @delete="pendingDelete = track"
          @retry="onRetry(track)"
          @retried="refresh()"
        />
      </div>
    </section>

    <ConfirmDialog
      :open="confirmingClear"
      :title="t('queue.clearTitle')"
      :message="t('queue.clearMessage', { count }, count)"
      :confirm-label="t('queue.clear')"
      :busy="clearing"
      @confirm="onClear"
      @cancel="confirmingClear = false"
    />
    <ConfirmDialog
      :open="pendingDelete !== null"
      :title="t('library.deleteTitle')"
      :message="deleteMessage"
      :confirm-label="t('library.delete')"
      :busy="deleting"
      @confirm="confirmDelete"
      @cancel="pendingDelete = null"
    />
    <TrackEditDialog
      v-if="editing"
      open
      :track="editing"
      @saved="onEdited"
      @changed="refresh()"
      @cancel="editingId = null"
    />
  </main>
</template>
