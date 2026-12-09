<script setup lang="ts">
import { ChevronLeft, ChevronRight, LayoutGrid, Link, List, Loader2, Music2, Plus, Search, Settings, X } from 'lucide-vue-next'
import type { TrackWithJob } from '~~/server/lib/tracks'
import { UPLOAD_ACCEPT, UPLOAD_EXTENSIONS, uploadExtension } from '~~/shared/upload'
import { youtubeVideoId } from '~~/shared/youtube'
import { parsePlaylistLink, playlistInVideoLink, playlistUrl, unsupportedYoutubeList, type PlaylistLink } from '~~/shared/playlist-link'
import { failure } from '~~/shared/error-codes'
import type { ErrorText } from '~/utils/errors'
import { LIBRARY_VIEWS, type LibraryView, pageLinks, paginate, parseLibraryView, parsePage } from '~/utils/library-view'

const { t, locale } = useI18n()
const { query, tracks, loading, uploading, uploadError, upload, importUrl, remove, retry, refresh } = useLibrary()

// The view is remembered per device, in a cookie rather than `localStorage`
// so the server renders the one chosen and hydration never swaps it.
const viewCookie = useCookie<string | null>('akapela-library-view', { maxAge: 60 * 60 * 24 * 365, sameSite: 'lax' })
const view = computed<LibraryView>({
  get: () => parseLibraryView(viewCookie.value),
  set: (next) => { viewCookie.value = next },
})
const VIEW_ICONS = { grid: LayoutGrid, list: List } as const

// The page lives in the URL, so coming back from a Track lands where the
// singer left. The whole Library is already here (the import poll needs all
// of it), so a page is a slice rather than another request.
const route = useRoute()
const currentPage = computed(() => paginate(tracks.value, parsePage(route.query.page)))

function pageQuery(page: number) {
  return { ...route.query, page: page > 1 ? String(page) : undefined }
}

// A page link keeps the route, which the router does not scroll for.
watch(() => route.query.page, () => window.scrollTo({ top: 0 }))

// A new search starts from its first page.
watch(query, () => {
  if (route.query.page) navigateTo({ query: pageQuery(1) }, { replace: true })
})
// Akapela's own title bar carries these links itself (`TitleBar.vue`); a
// browser tab has no title bar, so this is its only way to the Queue, Jobs,
// and Settings.
const { shown: hasTitleBar } = useTitleBar()

const fileInput = ref<HTMLInputElement | null>(null)
const pendingDelete = ref<TrackWithJob | null>(null)

// The same dialog the Track page opens, so a Track can be renamed or given
// cover art without leaving the Library. Held by id, so the dialog follows the
// list as it refreshes: an import finishing unlocks the cover while it is open.
const editingId = ref<string | null>(null)
const editing = computed(() => (editingId.value ? tracks.value.find(track => track.id === editingId.value) ?? null : null))
async function onEdited() {
  editingId.value = null
  await refresh()
}

// Deleting a Track takes its Queue Entries with it; say so, so it is not a
// surprise mid-party.
const { entries: queueEntries } = useQueue()
const deleteMessage = computed(() => {
  const track = pendingDelete.value
  if (!track) return ''
  const queued = queueEntries.value.filter(entry => entry.trackId === track.id).length
  return queued
    ? t('library.deleteMessageQueued', { title: track.title, count: queued }, queued)
    : t('library.deleteMessage', { title: track.title })
})
const deleting = ref(false)
const actionError = ref<ErrorText | null>(null)

/** The file types Akapela imports, listed the way the chosen Language lists alternatives. */
const uploadFormats = computed(() => new Intl.ListFormat(locale.value, { type: 'disjunction' })
  .format(UPLOAD_EXTENSIONS.map(ext => ext.toUpperCase())))

const urlInput = ref<HTMLInputElement | null>(null)
const urlFormOpen = ref(false)
const url = ref('')
const urlError = ref<ErrorText | null>(null)
const importingUrl = ref(false)

function pickFiles() {
  fileInput.value?.click()
}

async function onFilesChosen(event: Event) {
  const input = event.target as HTMLInputElement
  const files = Array.from(input.files ?? [])
  input.value = ''
  if (files.length) await upload(files)
}

/**
 * Dropping files on the library.
 *
 * The same import path the file picker uses, with the same validation and the
 * same messages — nothing new on the server, no new Job kind, no new state.
 * Anything unsupported is refused by name rather than silently ignored, and a
 * mixed drop imports none of it rather than importing some and dropping the
 * rest on the floor.
 *
 * Deliberately not here: dock and taskbar drops, and "Open with Akapela" file
 * associations. Both mean a cold start that arrives with a file already in
 * hand, which is real machinery for an affordance nobody asked for.
 */
const dragging = ref(false)
let dragDepth = 0

function onDragEnter(event: DragEvent) {
  if (!event.dataTransfer?.types.includes('Files')) return
  dragDepth++
  dragging.value = true
}

function onDragLeave() {
  dragDepth = Math.max(0, dragDepth - 1)
  if (dragDepth === 0) dragging.value = false
}

async function onDrop(event: DragEvent) {
  dragDepth = 0
  dragging.value = false
  const items = Array.from(event.dataTransfer?.files ?? [])
  if (!items.length) return

  // A dropped folder arrives as a zero-byte entry with no extension, which
  // `uploadExtension` refuses along with everything else unsupported.
  const refused = items.filter(file => !uploadExtension(file.name))
  if (refused.length) {
    const reason = describeFailure(failure('unsupportedUpload'), null, t).message
    uploadError.value = errorText(refused.map(file => t('library.uploadFailed', { file: file.name, reason })).join('\n'))
    return
  }
  await upload(items)
}

async function openUrlForm() {
  urlFormOpen.value = true
  await nextTick()
  urlInput.value?.focus()
}

function closeUrlForm() {
  urlFormOpen.value = false
  url.value = ''
  urlError.value = null
}

/** The playlist a pasted video link was opened from, offered in place of the one video. */
const playlistOfVideo = computed(() => playlistInVideoLink(url.value))

async function openPlaylist(playlist: PlaylistLink) {
  await navigateTo({ path: '/import/playlist', query: { url: playlistUrl(playlist) } })
}

async function submitUrl() {
  // A playlist or album is many Tracks, so it opens the checklist rather
  // than creating one.
  const playlist = parsePlaylistLink(url.value)
  if (playlist) {
    await openPlaylist(playlist)
    return
  }
  if (unsupportedYoutubeList(url.value) && !youtubeVideoId(url.value)) {
    urlError.value = describeFailure(failure('unsupportedYoutubeList'), null, t)
    return
  }
  if (!youtubeVideoId(url.value)) {
    urlError.value = describeFailure(failure('invalidYoutubeUrl'), null, t)
    return
  }
  importingUrl.value = true
  urlError.value = null
  try {
    await importUrl(url.value)
    closeUrlForm()
  }
  catch (error) {
    urlError.value = describeError(error, t)
  }
  finally {
    importingUrl.value = false
  }
}

async function confirmDelete() {
  if (!pendingDelete.value) return
  deleting.value = true
  actionError.value = null
  try {
    await remove(pendingDelete.value)
    pendingDelete.value = null
  }
  catch (error) {
    actionError.value = describeError(error, t)
  }
  finally {
    deleting.value = false
  }
}

async function onRetry(track: TrackWithJob) {
  actionError.value = null
  try {
    await retry(track)
  }
  catch (error) {
    actionError.value = describeError(error, t)
  }
}
</script>

<template>
  <main
    class="relative mx-auto max-w-6xl px-4 pb-36 pt-6 sm:pb-28 sm:pt-8"
    @dragenter.prevent="onDragEnter"
    @dragover.prevent
    @dragleave="onDragLeave"
    @drop.prevent="onDrop"
  >
    <div
      v-if="dragging"
      class="pointer-events-none fixed inset-3 z-40 flex items-center justify-center rounded-[12px] border-2 border-dashed border-accent bg-ground/80"
      aria-hidden="true"
    >
      <p class="text-sm font-bold text-text">
        {{ t('library.dropToImport') }}
      </p>
    </div>

    <header class="mb-6 flex flex-wrap items-center justify-between gap-4">
      <h1 class="text-3xl font-extrabold tracking-tight">
        {{ t('library.title') }}
      </h1>
      <div class="flex flex-wrap items-center gap-2">
        <QueueLink v-if="!hasTitleBar" />
        <JobsLink v-if="!hasTitleBar" />
        <NuxtLink
          v-if="!hasTitleBar"
          to="/settings"
          class="flex size-11 shrink-0 items-center justify-center rounded-full text-text-muted transition hover:bg-surface-mid hover:text-text"
          :aria-label="t('library.settings')"
        >
          <Settings class="size-5" />
        </NuxtLink>
        <button
          type="button"
          class="inline-flex items-center gap-2 rounded-pill border border-border-light px-5 py-3 text-sm font-bold text-text transition hover:border-text"
          @click="openUrlForm"
        >
          <Link class="size-4" />
          {{ t('library.fromLink') }}
        </button>
        <button
          type="button"
          class="inline-flex items-center gap-2 rounded-pill bg-accent shadow-glow px-5 py-3 text-sm font-bold text-accent-ink transition hover:brightness-110 disabled:opacity-60"
          :disabled="uploading"
          @click="pickFiles"
        >
          <Loader2
            v-if="uploading"
            class="size-4 animate-spin"
          />
          <Plus
            v-else
            class="size-4"
          />
          {{ t('library.importFile') }}
        </button>
      </div>
      <input
        ref="fileInput"
        type="file"
        class="sr-only"
        :accept="UPLOAD_ACCEPT"
        multiple
        tabindex="-1"
        @change="onFilesChosen"
      >
    </header>

    <form
      v-if="urlFormOpen"
      class="mb-6 rounded-[8px] bg-surface p-4 shadow-[var(--shadow-medium)]"
      :aria-label="t('library.importFromLink')"
      novalidate
      @submit.prevent="submitUrl"
    >
      <label
        for="import-url"
        class="mb-2 block text-sm font-bold"
      >
        {{ t('library.pasteLink') }}
      </label>
      <div class="flex flex-col gap-2 sm:flex-row">
        <input
          id="import-url"
          ref="urlInput"
          v-model.trim="url"
          type="url"
          inputmode="url"
          autocomplete="off"
          spellcheck="false"
          placeholder="https://"
          class="min-w-0 flex-1 appearance-none rounded-pill bg-surface-mid px-5 py-3 text-base text-text shadow-[var(--shadow-inset-border)] outline-none placeholder:text-text-muted focus:shadow-[var(--shadow-inset-border),0_0_0_2px_var(--color-text)]"
          :aria-invalid="urlError !== null"
          :aria-describedby="urlError ? 'import-url-error' : undefined"
          @keydown.escape="closeUrlForm"
        >
        <div class="flex gap-2">
          <button
            type="submit"
            class="inline-flex flex-1 items-center justify-center gap-2 rounded-pill bg-accent shadow-glow px-5 py-3 text-sm font-bold text-accent-ink transition hover:brightness-110 disabled:opacity-60 sm:flex-none"
            :disabled="importingUrl || !url"
          >
            <Loader2
              v-if="importingUrl"
              class="size-4 animate-spin"
            />
            <Plus
              v-else
              class="size-4"
            />
            {{ t('library.import') }}
          </button>
          <button
            type="button"
            class="flex size-12 shrink-0 items-center justify-center rounded-full text-text-muted transition hover:bg-surface-mid hover:text-text"
            :aria-label="t('common.cancel')"
            @click="closeUrlForm"
          >
            <X class="size-4" />
          </button>
        </div>
      </div>
      <button
        v-if="playlistOfVideo"
        type="button"
        class="mt-3 inline-flex min-h-11 items-center text-left text-sm font-bold text-text underline-offset-2 hover:underline"
        @click="openPlaylist(playlistOfVideo)"
      >
        {{ t('library.importWholePlaylist') }}
      </button>
      <ErrorMessage
        id="import-url-error"
        class="mt-3"
        :error="urlError"
      />
    </form>

    <div class="mb-6 flex items-center gap-2">
      <label class="relative block min-w-0 flex-1">
        <Search class="pointer-events-none absolute left-4 top-1/2 size-4 -translate-y-1/2 text-text-muted" />
        <input
          v-model.trim="query"
          type="search"
          :placeholder="t('library.search')"
          class="w-full appearance-none rounded-pill bg-surface-mid py-3 pl-11 pr-11 text-base text-text shadow-[var(--shadow-inset-border)] outline-none placeholder:text-text-muted focus:shadow-[var(--shadow-inset-border),0_0_0_2px_var(--color-text)] [&::-webkit-search-cancel-button]:hidden"
          :aria-label="t('library.searchLabel')"
        >
        <button
          v-if="query"
          type="button"
          class="absolute right-2 top-1/2 flex size-8 -translate-y-1/2 items-center justify-center rounded-full text-text-muted hover:text-text"
          :aria-label="t('library.clearSearch')"
          @click="query = ''"
        >
          <X class="size-4" />
        </button>
      </label>
      <div
        class="flex shrink-0 items-center gap-1 rounded-pill bg-surface-mid p-1"
        role="group"
        :aria-label="t('library.view')"
      >
        <button
          v-for="option in LIBRARY_VIEWS"
          :key="option"
          type="button"
          class="flex size-10 items-center justify-center rounded-pill transition"
          :class="option === view
            ? 'bg-text text-ground'
            : 'text-text-muted hover:text-text'"
          :aria-pressed="option === view"
          :aria-label="t(`library.views.${option}`)"
          :title="t(`library.views.${option}`)"
          @click="view = option"
        >
          <component
            :is="VIEW_ICONS[option]"
            class="size-4"
          />
        </button>
      </div>
    </div>

    <ErrorMessage
      class="mb-6 whitespace-pre-wrap rounded-[6px] bg-surface p-3"
      :error="uploadError"
    />
    <ErrorMessage
      class="mb-6 rounded-[6px] bg-surface p-3"
      :error="actionError"
    />

    <template v-if="tracks.length">
      <section
        v-if="view === 'grid'"
        class="grid grid-cols-2 gap-3 sm:grid-cols-3 sm:gap-4 md:grid-cols-4 lg:grid-cols-5"
        :aria-label="t('library.tracks')"
      >
        <TrackCard
          v-for="track in currentPage.items"
          :key="track.id"
          :track="track"
          @edit="editingId = track.id"
          @delete="pendingDelete = track"
          @retry="onRetry(track)"
          @retried="refresh()"
        />
      </section>

      <section
        v-else
        class="rounded-[8px] bg-surface p-1 sm:p-2"
        :aria-label="t('library.tracks')"
      >
        <ul class="flex flex-col">
          <TrackRow
            v-for="track in currentPage.items"
            :key="track.id"
            :track="track"
            @edit="editingId = track.id"
            @delete="pendingDelete = track"
            @retry="onRetry(track)"
            @retried="refresh()"
          />
        </ul>
      </section>

      <nav
        v-if="currentPage.pageCount > 1"
        class="mt-6 flex flex-col items-center gap-3 sm:flex-row sm:justify-between"
        :aria-label="t('library.pagination')"
      >
        <p class="text-sm text-text-muted">
          {{ t('library.showing', { first: currentPage.first, last: currentPage.last, total: currentPage.total }) }}
        </p>
        <ul class="flex items-center gap-1">
          <li>
            <NuxtLink
              v-if="currentPage.page > 1"
              :to="{ query: pageQuery(currentPage.page - 1) }"
              class="flex size-10 items-center justify-center rounded-full text-text-muted transition hover:bg-surface-mid hover:text-text"
              :aria-label="t('library.previousPage')"
            >
              <ChevronLeft class="size-4" />
            </NuxtLink>
            <span
              v-else
              class="flex size-10 items-center justify-center text-text-muted opacity-40"
              aria-hidden="true"
            >
              <ChevronLeft class="size-4" />
            </span>
          </li>
          <li
            v-for="(link, index) in pageLinks(currentPage.page, currentPage.pageCount)"
            :key="link === 'gap' ? `gap-${index}` : link"
          >
            <span
              v-if="link === 'gap'"
              class="flex size-10 items-center justify-center text-sm text-text-muted"
              aria-hidden="true"
            >…</span>
            <NuxtLink
              v-else
              :to="{ query: pageQuery(link) }"
              class="flex h-10 min-w-10 items-center justify-center rounded-pill px-3 text-sm font-bold tabular-nums transition"
              :class="link === currentPage.page
                ? 'bg-text text-ground'
                : 'text-text-muted hover:bg-surface-mid hover:text-text'"
              :aria-label="t('library.page', { page: link })"
              :aria-current="link === currentPage.page ? 'page' : undefined"
            >
              {{ link }}
            </NuxtLink>
          </li>
          <li>
            <NuxtLink
              v-if="currentPage.page < currentPage.pageCount"
              :to="{ query: pageQuery(currentPage.page + 1) }"
              class="flex size-10 items-center justify-center rounded-full text-text-muted transition hover:bg-surface-mid hover:text-text"
              :aria-label="t('library.nextPage')"
            >
              <ChevronRight class="size-4" />
            </NuxtLink>
            <span
              v-else
              class="flex size-10 items-center justify-center text-text-muted opacity-40"
              aria-hidden="true"
            >
              <ChevronRight class="size-4" />
            </span>
          </li>
        </ul>
      </nav>
    </template>

    <section
      v-else-if="!loading"
      class="flex flex-col items-center justify-center rounded-[8px] bg-surface px-6 py-16 text-center shadow-[var(--shadow-medium)]"
    >
      <div class="mb-5 flex size-20 items-center justify-center rounded-full bg-surface-mid">
        <Music2 class="size-9 text-text-muted" />
      </div>
      <template v-if="query">
        <h2 class="text-lg font-semibold">
          {{ t('library.noMatches', { query }) }}
        </h2>
        <p class="mt-2 max-w-sm text-sm text-text-muted">
          {{ t('library.noMatchesHint') }}
        </p>
      </template>
      <template v-else>
        <h2 class="text-lg font-semibold">
          {{ t('library.emptyTitle') }}
        </h2>
        <p class="mt-2 max-w-sm text-sm text-text-muted">
          {{ t('library.emptyBody', { formats: uploadFormats }) }}
        </p>
        <div class="mt-6 flex flex-wrap justify-center gap-2">
          <button
            type="button"
            class="inline-flex items-center gap-2 rounded-pill border border-border-light px-6 py-3 text-sm font-bold text-text transition hover:border-text"
            @click="openUrlForm"
          >
            <Link class="size-4" />
            {{ t('library.fromLink') }}
          </button>
          <button
            type="button"
            class="inline-flex items-center gap-2 rounded-pill bg-accent shadow-glow px-6 py-3 text-sm font-bold text-accent-ink transition hover:brightness-110"
            @click="pickFiles"
          >
            <Plus class="size-4" />
            {{ t('library.importFile') }}
          </button>
        </div>
      </template>
    </section>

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
