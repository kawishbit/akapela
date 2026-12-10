import { describe, expect, test } from 'vitest'
import { libraryFilterCounts, matchesLibraryFilter, pageLinks, paginate, parseLibraryFilter, parseLibrarySort, parseLibraryView, parsePage, sortLibrary, type FilterableTrack } from '../../app/utils/library-view'

describe('parseLibraryView', () => {
  test('reads the list back, and anything else as the grid', () => {
    expect(parseLibraryView('list')).toBe('list')
    expect(parseLibraryView('grid')).toBe('grid')
    expect(parseLibraryView(undefined)).toBe('grid')
    expect(parseLibraryView('table')).toBe('grid')
  })
})

describe('parsePage', () => {
  test('reads a whole number from the query', () => {
    expect(parsePage('3')).toBe(3)
    expect(parsePage(['2', '5'])).toBe(2)
  })

  test('falls back to the first page for anything else', () => {
    expect(parsePage(undefined)).toBe(1)
    expect(parsePage('0')).toBe(1)
    expect(parsePage('-2')).toBe(1)
    expect(parsePage('1.5')).toBe(1)
    expect(parsePage('two')).toBe(1)
    expect(parsePage(null)).toBe(1)
  })
})

describe('paginate', () => {
  const items = Array.from({ length: 25 }, (_, i) => i + 1)

  test('slices the page asked for', () => {
    expect(paginate(items, 2, 10)).toEqual({
      items: [11, 12, 13, 14, 15, 16, 17, 18, 19, 20],
      page: 2,
      pageCount: 3,
      first: 11,
      last: 20,
      total: 25,
    })
  })

  test('the last page holds what is left', () => {
    const page = paginate(items, 3, 10)
    expect(page.items).toEqual([21, 22, 23, 24, 25])
    expect([page.first, page.last]).toEqual([21, 25])
  })

  test('a page past the end shows the last one', () => {
    expect(paginate(items, 9, 10).page).toBe(3)
  })

  test('a page before the start shows the first', () => {
    expect(paginate(items, 0, 10).page).toBe(1)
  })

  test('an empty list is one empty page', () => {
    expect(paginate([], 4, 10)).toEqual({ items: [], page: 1, pageCount: 1, first: 0, last: 0, total: 0 })
  })
})

describe('pageLinks', () => {
  test('lists every page when there are few', () => {
    expect(pageLinks(1, 1)).toEqual([1])
    expect(pageLinks(2, 5)).toEqual([1, 2, 3, 4, 5])
  })

  test('leaves out runs in the middle', () => {
    expect(pageLinks(1, 10)).toEqual([1, 2, 'gap', 10])
    expect(pageLinks(5, 10)).toEqual([1, 'gap', 4, 5, 6, 'gap', 10])
    expect(pageLinks(10, 10)).toEqual([1, 'gap', 9, 10])
  })

  test('shows a single left-out page rather than a gap', () => {
    expect(pageLinks(4, 10)).toEqual([1, 2, 3, 4, 5, 'gap', 10])
    expect(pageLinks(7, 10)).toEqual([1, 'gap', 6, 7, 8, 9, 10])
  })
})

const track = (title: string, importState: FilterableTrack['importState'], separationState: FilterableTrack['separationState']): FilterableTrack =>
  ({ title, importState, separationState })

describe('library filters', () => {
  const ready = track('Ready', 'ready', 'none')
  const stems = track('Stems', 'ready', 'ready')
  const importing = track('Importing', 'importing', 'none')
  const separating = track('Separating', 'ready', 'separating')
  const failedImport = track('Failed import', 'failed', 'none')
  const failedSeparation = track('Failed separation', 'ready', 'failed')
  const all = [ready, stems, importing, separating, failedImport, failedSeparation]

  test('Stems ready is a Track that can be sung over its Stems now', () => {
    expect(all.filter(t => matchesLibraryFilter(t, 'stems'))).toEqual([stems])
  })

  test('Working on it is anything the worker is still busy with', () => {
    expect(all.filter(t => matchesLibraryFilter(t, 'working'))).toEqual([importing, separating])
  })

  test('Needs attention is anything that failed', () => {
    expect(all.filter(t => matchesLibraryFilter(t, 'attention'))).toEqual([failedImport, failedSeparation])
  })

  test('counts every chip at once', () => {
    expect(libraryFilterCounts(all)).toEqual({ all: 6, stems: 1, working: 2, attention: 2 })
  })

  test('reads a filter from the query, and anything else as all', () => {
    expect(parseLibraryFilter('working')).toBe('working')
    expect(parseLibraryFilter(['attention'])).toBe('attention')
    expect(parseLibraryFilter('lyrics')).toBe('all')
    expect(parseLibraryFilter(undefined)).toBe('all')
  })
})

describe('sortLibrary', () => {
  const list = [track('banana', 'ready', 'none'), track('Äpfel', 'ready', 'none'), track('Track 10', 'ready', 'none'), track('Track 9', 'ready', 'none')]

  test('keeps the server order for recently added', () => {
    expect(sortLibrary(list, 'recent', 'en').map(t => t.title)).toEqual(['banana', 'Äpfel', 'Track 10', 'Track 9'])
  })

  test('sorts A to Z ignoring case and accents, with numbers in number order', () => {
    expect(sortLibrary(list, 'az', 'en').map(t => t.title)).toEqual(['Äpfel', 'banana', 'Track 9', 'Track 10'])
  })

  test('reads a sort back, and anything else as recently added', () => {
    expect(parseLibrarySort('az')).toBe('az')
    expect(parseLibrarySort('za')).toBe('recent')
  })
})
