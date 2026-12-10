import type { StemLevels } from '~~/shared/backing-source'
import type { TrackDetail } from '~~/server/lib/tracks'
import type { ErrorText } from '~/utils/errors'

const SAVE_DEBOUNCE_MS = 300

/**
 * A Track's Stem Levels, as the Mixing desk's faders move them.
 *
 * They are live on the player, which is where they change and which
 * remembers them on the Track, so the faders show the player's while it holds
 * this Track. Otherwise there is nothing playing to hear them on, and a move
 * is only remembered, once the faders stop. The Track may not have loaded yet
 * on a first visit, so every read allows for it being missing.
 */
export function useTrackStemLevels(track: () => TrackDetail | null | undefined, onSaved: () => void) {
  const { t } = useI18n()
  const player = usePlayer()
  const error = ref<ErrorText | null>(null)

  const isCurrent = computed(() => track() != null && player.state.value.track?.id === track()!.id)
  /** What was last moved here while the player held another Track, until the Track itself says so. */
  const moved = ref<StemLevels | null>(null)
  watch(() => track()?.stemLevels, () => (moved.value = null))

  const levels = computed(() =>
    isCurrent.value ? player.state.value.stemLevels : moved.value ?? track()?.stemLevels ?? null)

  let timer: ReturnType<typeof setTimeout> | undefined
  onBeforeUnmount(() => clearTimeout(timer))

  function set(next: StemLevels) {
    const current = track()
    if (!current) return
    if (isCurrent.value) return player.setStemLevels(next)
    moved.value = next
    clearTimeout(timer)
    timer = setTimeout(() => {
      $fetch<unknown>(`/api/tracks/${current.id}/backing-source`, { method: 'PUT', body: { stemLevels: next } })
        .then(() => {
          error.value = null
          onSaved()
        })
        .catch((failure) => {
          error.value = describeError(failure, t)
        })
    }, SAVE_DEBOUNCE_MS)
  }

  return { levels, set, error }
}
