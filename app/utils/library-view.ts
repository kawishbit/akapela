/** How the Library lays its Tracks out: cover-art cards, or one Track per row. */
export type LibraryView = 'grid' | 'list'

export const LIBRARY_VIEWS: LibraryView[] = ['grid', 'list']

/**
 * Tracks on one page of the Library. 60 fills whole rows at every grid width
 * the page has (2, 3, 4, and 5 columns), so no page ends on a ragged row.
 */
export const LIBRARY_PAGE_SIZE = 60

/** A stored or requested view, or the grid when it is anything else. */
export function parseLibraryView(value: unknown): LibraryView {
  return value === 'list' ? 'list' : 'grid'
}

/** The page asked for in a route's `?page=`, or the first when it is missing or not a whole number above zero. */
export function parsePage(value: unknown): number {
  const raw = Array.isArray(value) ? value[0] : value
  if (typeof raw !== 'string' || !/^\d+$/.test(raw)) return 1
  const page = Number(raw)
  return page >= 1 ? page : 1
}

export interface Page<T> {
  items: T[]
  /** The page shown, which is the one asked for pulled back into range. */
  page: number
  pageCount: number
  /** The 1-based position of the page's first and last item in the whole list, both 0 when it is empty. */
  first: number
  last: number
  total: number
}

/**
 * One page of `items`. A page past the end — after a delete or a narrower
 * search — shows the last one rather than nothing, and an empty list is a
 * single empty page.
 */
export function paginate<T>(items: readonly T[], page: number, size: number = LIBRARY_PAGE_SIZE): Page<T> {
  const total = items.length
  const pageCount = Math.max(1, Math.ceil(total / size))
  const shown = Math.min(Math.max(1, Math.floor(page)), pageCount)
  const start = (shown - 1) * size
  const slice = items.slice(start, start + size)
  return {
    items: slice,
    page: shown,
    pageCount,
    first: slice.length ? start + 1 : 0,
    last: start + slice.length,
    total,
  }
}

/**
 * The page numbers to offer: the first, the last, and the current one with
 * its neighbours, with `'gap'` where a run is left out. A gap never stands in
 * for a single page — that page is shown instead, since it takes the same room.
 */
export function pageLinks(page: number, pageCount: number): (number | 'gap')[] {
  const wanted = [...new Set([1, page - 1, page, page + 1, pageCount])]
    .filter(n => n >= 1 && n <= pageCount)
    .sort((a, b) => a - b)
  const links: (number | 'gap')[] = []
  let previous = 0
  for (const n of wanted) {
    if (n - previous === 2) links.push(n - 1)
    else if (n - previous > 2) links.push('gap')
    links.push(n)
    previous = n
  }
  return links
}

/** How the Library is ordered: newest import first, which is how the server lists it, or by title. */
export type LibrarySort = 'recent' | 'az'
export const LIBRARY_SORTS: LibrarySort[] = ['recent', 'az']

/** A stored or requested order, or newest first when it is anything else. */
export function parseLibrarySort(value: unknown): LibrarySort {
  return value === 'az' ? 'az' : 'recent'
}

/**
 * The Library's filter chips. Each one answers a question a singer actually
 * asks of a long Library: what can I sing over Stems right now, what is the
 * worker still busy with, and what went wrong and wants me.
 */
export type LibraryFilter = 'all' | 'stems' | 'working' | 'attention'
export const LIBRARY_FILTERS: LibraryFilter[] = ['all', 'stems', 'working', 'attention']

/** A requested filter, or every Track when it is anything else. */
export function parseLibraryFilter(value: unknown): LibraryFilter {
  const raw = Array.isArray(value) ? value[0] : value
  return LIBRARY_FILTERS.includes(raw as LibraryFilter) ? raw as LibraryFilter : 'all'
}

/** What a filter chip needs to know about a Track. */
export interface FilterableTrack {
  title: string
  importState: 'importing' | 'ready' | 'failed'
  separationState: 'none' | 'separating' | 'ready' | 'failed'
}

/** Whether `track` belongs under `filter`. */
export function matchesLibraryFilter(track: FilterableTrack, filter: LibraryFilter): boolean {
  switch (filter) {
    case 'all':
      return true
    case 'stems':
      return track.importState === 'ready' && track.separationState === 'ready'
    case 'working':
      return track.importState === 'importing' || track.separationState === 'separating'
    case 'attention':
      return track.importState === 'failed' || track.separationState === 'failed'
  }
}

/** How many Tracks each filter chip would show, so the chips can say so. */
export function libraryFilterCounts(tracks: readonly FilterableTrack[]): Record<LibraryFilter, number> {
  return Object.fromEntries(LIBRARY_FILTERS.map(filter =>
    [filter, tracks.filter(track => matchesLibraryFilter(track, filter)).length])) as Record<LibraryFilter, number>
}

/**
 * The Library in the chosen order. The server already sends newest first, so
 * `recent` keeps its order; `az` sorts by title the way the singer's Language
 * sorts, ignoring case and accents.
 */
export function sortLibrary<T extends Pick<FilterableTrack, 'title'>>(tracks: readonly T[], sort: LibrarySort, locale: string): T[] {
  if (sort === 'recent') return [...tracks]
  const collator = new Intl.Collator(locale, { sensitivity: 'base', numeric: true })
  return [...tracks].sort((a, b) => collator.compare(a.title, b.title))
}
