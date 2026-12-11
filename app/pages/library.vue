<script setup lang="ts">
import { ChevronLeft, ChevronRight, LayoutGrid, Link, List, Loader2, Music2, Upload } from 'lucide-vue-next'
import type { TrackWithJob } from '~~/server/lib/tracks'
import { UPLOAD_ACCEPT, UPLOAD_EXTENSIONS } from '~~/shared/upload'
import type { ErrorText } from '~/utils/errors'
import {
  LIBRARY_FILTERS,
  LIBRARY_SORTS,
  LIBRARY_VIEWS,
  type LibrarySort,
  type LibraryView,
  libraryFilterCounts,
  matchesLibraryFilter,
  pageLinks,
  paginate,
  parseLibraryFilter,
  parseLibrarySort,
  parseLibraryView,
  parsePage,
  sortLibrary,
} from '~/utils/library-view'

/**
 * The whole Library, as a wall of posters (or one Track per row). The search
 * box is the header's (`SearchBox.vue`), which keeps the words in `?q=`; the
 * filter chips and the page are in the URL too, so coming back from a Track
 * lands where the singer left.
 */
const { t, locale } = useI18n()
const route = useRoute()
const { query, tracks, loading, remove, retry, refresh } = useLibrary()

useHead(() => ({ title: t('app.pageTitle', { page: t('nav.library') }) }))

// The search is the header box's, carried in the URL.
watch(() => route.query.q, (q) => {
  query.value = typeof q === 'string' ? q.trim() : ''
}, { immediate: true })

// The view and the order are remembered per device, in cookies rather than
// `localStorage` so the server renders the ones chosen and hydration never
// swaps them.
const cookieOptions = { maxAge: 60 * 60 * 24 * 365, sameSite: 'lax' as const }
const viewCookie = useCookie<string | null>('akapela-library-view', cookieOptions)
const view = computed<LibraryView>({
  get: () => parseLibraryView(viewCookie.value),
  set: (next) => { viewCookie.value = next },
})
const VIEW_ICONS = { grid: LayoutGrid, list: List } as const
const sortCookie = useCookie<string | null>('akapela-library-sort', cookieOptions)
const sort = computed<LibrarySort>({
  get: () => parseLibrarySort(sortCookie.value),
  set: (next) => { sortCookie.value = next },
})

const filter = computed(() => parseLibraryFilter(route.query.filter))
const counts = computed(() => libraryFilterCounts(tracks.value))
const shown = computed(() => sortLibrary(
  tracks.value.filter(track => matchesLibraryFilter(track, filter.value)), sort.value, locale.value))

// The whole Library is already here (the import poll needs all of it), so a
// page is a slice rather than another request.
const currentPage = computed(() => paginate(shown.value, parsePage(route.query.page)))

function pageQuery(page: number) {
  return { ...route.query, page: page > 1 ? String(page) : undefined }
}
function filterQuery(next: string) {
  return { ...route.query, filter: next === 'all' ? undefined : next, page: undefined }
}

// A page link keeps the route, which the router does not scroll for.
watch(() => route.query.page, () => window.scrollTo({ top: 0 }))

/** The file types Akapela imports, listed the way the chosen Language lists alternatives. */
const uploadFormats = computed(() => new Intl.ListFormat(locale.value, { type: 'disjunction' })
  .format(UPLOAD_EXTENSIONS.map(ext => ext.toUpperCase())))

// The empty Library's own two ways in, through the shared importer.
const importer = useImporter()
const fileInput = useTemplateRef<HTMLInputElement>('fileInput')
async function onFilesChosen(event: Event) {
  const target = event.target as HTMLInputElement
  const files = Array.from(target.files ?? [])
  target.value = ''
  if (files.length) await importer.upload(files)
}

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
  <main class="mx-auto max-w-7xl px-6 pb-44 pt-6 sm:pb-32">
    <header class="mb-5 flex flex-wrap items-end justify-between gap-4">
      <div>
        <h1 class="text-4xl font-black leading-none tracking-tight sm:text-5xl">
          {{ t('library.title') }}
        </h1>
        <p
          v-if="query"
          class="mt-2 text-sm text-text-muted"
        >
          {{ t('library.searchingFor', { query }) }}
        </p>
      </div>
      <div
        v-if="tracks.length"
        class="flex flex-wrap items-center gap-2"
      >
        <div
          class="flex items-center gap-1 rounded-pill bg-surface p-1"
          role="group"
          :aria-label="t('library.sort.label')"
        >
          <button
            v-for="option in LIBRARY_SORTS"
            :key="option"
            type="button"
            class="h-8 rounded-pill px-3.5 text-xs font-bold transition"
            :class="option === sort ? 'bg-text text-ground' : 'text-text-muted hover:text-text'"
            :aria-pressed="option === sort"
            @click="sort = option"
          >
            {{ t(`library.sort.${option}`) }}
          </button>
        </div>
        <div
          class="flex items-center gap-1 rounded-pill bg-surface p-1"
          role="group"
          :aria-label="t('library.view')"
        >
          <button
            v-for="option in LIBRARY_VIEWS"
            :key="option"
            type="button"
            class="flex size-8 items-center justify-center rounded-pill transition"
            :class="option === view ? 'bg-text text-ground' : 'text-text-muted hover:text-text'"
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
    </header>

    <nav
      v-if="tracks.length"
      class="mb-6 flex flex-wrap gap-2"
      :aria-label="t('library.filters.label')"
    >
      <NuxtLink
        v-for="option in LIBRARY_FILTERS"
        :key="option"
        :to="{ query: filterQuery(option) }"
        replace
        class="inline-flex h-9 items-center gap-1.5 rounded-pill px-4 text-sm font-bold transition"
        :class="option === filter ? 'bg-text text-ground' : 'bg-surface text-text-muted hover:text-text'"
        :aria-current="option === filter ? 'true' : undefined"
      >
        {{ t(`library.filters.${option}`) }}
        <span class="tabular-nums opacity-70">{{ counts[option] }}</span>
      </NuxtLink>
    </nav>

    <ErrorMessage
      class="mb-6 rounded-[12px] bg-surface p-3"
      :error="actionError"
    />

    <template v-if="currentPage.items.length">
      <section
        v-if="view === 'grid'"
        class="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6"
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
        class="rounded-[20px] bg-surface p-1.5 sm:p-2"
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
        class="mt-8 flex flex-col items-center gap-3 sm:flex-row sm:justify-between"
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

    <!-- Searched or filtered down to nothing. -->
    <section
      v-else-if="!loading && (query || tracks.length)"
      class="flex flex-col items-center justify-center rounded-[22px] bg-surface px-6 py-16 text-center"
    >
      <div class="mb-5 flex size-20 items-center justify-center rounded-full bg-card">
        <Music2 class="size-9 text-text-muted" />
      </div>
      <h2 class="text-xl font-extrabold tracking-tight">
        {{ query ? t('library.noMatches', { query }) : t('library.noFilterMatches') }}
      </h2>
      <p class="mt-2 max-w-sm text-sm text-text-muted">
        {{ query ? t('library.noMatchesHint') : t('library.noFilterMatchesHint') }}
      </p>
    </section>

    <!-- Nothing in the Library at all: the whole page is somewhere to drop songs. -->
    <section
      v-else-if="!loading"
      class="mt-[18px] flex min-h-[min(560px,65vh)] flex-col items-center justify-center gap-3.5 rounded-[22px] border-2 border-dashed border-border bg-surface/60 px-6 py-14 text-center"
    >
      <div class="flex size-[84px] items-center justify-center rounded-full bg-card text-accent-text">
        <Upload class="size-9" />
      </div>
      <h2 class="text-[30px] font-black tracking-[-0.03em]">
        {{ t('library.dropTitle') }}
      </h2>
      <p class="max-w-[46ch] text-text-muted">
        {{ t('library.dropBody', { formats: uploadFormats }) }}
      </p>
      <div class="flex flex-wrap justify-center gap-2.5">
        <button
          type="button"
          class="inline-flex h-[52px] items-center gap-2 rounded-pill bg-accent px-[26px] text-[15px] font-bold text-accent-ink shadow-glow transition hover:brightness-110 disabled:opacity-60"
          :disabled="importer.uploading.value"
          @click="fileInput?.click()"
        >
          <Loader2
            v-if="importer.uploading.value"
            class="size-5 animate-spin"
          />
          <Upload
            v-else
            class="size-5"
          />
          {{ t('importForm.chooseFiles') }}
        </button>
        <button
          type="button"
          class="inline-flex h-[52px] items-center gap-2 rounded-pill border border-border px-[26px] text-[15px] font-bold text-text transition hover:border-text"
          @click="importer.open()"
        >
          <Link class="size-5" />
          {{ t('library.dropPasteLink') }}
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
      <ErrorMessage
        class="max-w-xl whitespace-pre-wrap"
        :error="importer.error.value"
      />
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
