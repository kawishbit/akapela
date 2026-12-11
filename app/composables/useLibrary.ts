import type { TrackWithJob } from '~~/server/lib/tracks'

const POLL_MS = 1000

/**
 * The library: every Track with its latest job, searchable by title or artist.
 * While any Track is importing or separating the list is re-fetched on a short interval so
 * progress, completion, and failure show up without a reload.
 */
export function useLibrary() {
  const player = usePlayer()
  // Every import is a Job; asking the shared list again is what wakes the
  // Jobs badge's poll.
  const { refresh: refreshJobs } = useJobs()
  const query = ref('')
  // Bumped by `useImporter` whenever a Track arrives from anywhere, so every
  // Library on screen (the Library page, Tonight's shelf) picks it up.
  const version = useState<number>('akapela-library-version', () => 0)

  // Keyed by the search, so Tonight's whole Library and a searched Library
  // page never hand each other a cached list.
  const { data, refresh, status } = useAsyncData<TrackWithJob[]>(
    () => query.value ? `library:${query.value}` : 'library',
    () => $fetch<TrackWithJob[]>('/api/tracks', { query: { q: query.value || undefined } }),
    { default: () => [] },
  )
  watch(version, () => void refresh())
  const tracks = computed(() => data.value ?? [])
  // A separating card links to its Job, so it is watched until it is done too.
  const importing = computed(() => tracks.value.some(track =>
    track.importState === 'importing' || track.separationState === 'separating'))

  let timer: ReturnType<typeof setTimeout> | undefined
  function stopPolling() {
    if (timer) clearTimeout(timer)
    timer = undefined
  }
  function schedulePoll() {
    stopPolling()
    if (!importing.value) return
    timer = setTimeout(async () => {
      await refresh()
      schedulePoll()
    }, POLL_MS)
  }
  watch(importing, schedulePoll, { immediate: true })
  onBeforeUnmount(stopPolling)

  async function remove(track: TrackWithJob) {
    // Let go of the Track's audio first, so nothing of it is still streaming
    // while its files are removed.
    if (player.state.value.track?.id === track.id) player.close()
    await $fetch(`/api/tracks/${track.id}`, { method: 'DELETE' })
    await Promise.all([refresh(), refreshJobs()])
  }

  async function retry(track: TrackWithJob) {
    await $fetch(`/api/tracks/${track.id}/retry`, { method: 'POST' })
    await Promise.all([refresh(), refreshJobs()])
  }

  return {
    query,
    tracks,
    loading: computed(() => status.value === 'pending' && tracks.value.length === 0),
    remove,
    retry,
    /** Fetches the list again, and the Jobs with it: after something else started an import. */
    refresh: () => Promise.all([refresh(), refreshJobs()]),
  }
}
