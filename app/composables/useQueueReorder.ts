import type { Ref } from 'vue'
import type { QueueEntryWithTrack } from '~~/server/lib/queue'
import type { ErrorText } from '~/utils/errors'

/**
 * Changing the Queue from a list of its rows: one change at a time per entry,
 * moving a row with the arrow keys on its handle, and dragging it with a
 * finger or a mouse alike.
 *
 * `list` is the element whose children are the rows, and `offset` is where the
 * first of them sits in the whole Queue: Tonight shows who is up on the stage
 * and only the rest in Next up, so its first row is entry 1.
 */
export function useQueueReorder(list: Ref<HTMLElement | null>, offset = 0) {
  const { t } = useI18n()
  const { entries, holding, move, preview } = useQueue()

  const busyId = ref<string | null>(null)
  const actionError = ref<ErrorText | null>(null)
  const draggingId = ref<string | null>(null)

  /**
   * Runs one change to an entry, reporting any failure but the entry already
   * being gone: another device took it out first, and the refresh has caught up.
   */
  async function act(entry: QueueEntryWithTrack, action: () => Promise<void>) {
    busyId.value = entry.id
    actionError.value = null
    try {
      await action()
    }
    catch (failure) {
      const status = (failure as { statusCode?: number }).statusCode
      if (status !== 404) actionError.value = describeError(failure, t)
    }
    finally {
      busyId.value = null
    }
  }

  /** Arrow keys on a row's handle: move it one place, and keep focus on it so the next press carries on. */
  async function onKeyboardMove(entry: QueueEntryWithTrack, index: number) {
    const done = act(entry, () => move(entry, index))
    await nextTick()
    document.querySelector<HTMLElement>(`[data-queue-handle="${entry.id}"]`)?.focus()
    await done
  }

  /**
   * Dragging by a row's handle: pointer events captured on the handle, the
   * row shown where it would land as the pointer crosses its neighbours, and
   * one move sent when it is let go. While a row is held, polls leave the
   * list alone (`holding`), so an incoming poll never snaps it out from under
   * the finger.
   */
  function onDragStart(entry: QueueEntryWithTrack, event: PointerEvent) {
    if (event.pointerType === 'mouse' && event.button !== 0) return
    const handle = event.currentTarget as HTMLElement
    handle.setPointerCapture(event.pointerId)
    const from = entries.value.findIndex(candidate => candidate.id === entry.id)
    draggingId.value = entry.id
    holding.value = true

    // The rows' boxes are only true once the last preview has rendered, so a
    // pointer that moves faster than that waits for it.
    let rendering = false
    const onMove = async (moveEvent: PointerEvent) => {
      if (rendering) return
      const rows = Array.from(list.value?.children ?? []) as HTMLElement[]
      const at = rows.findIndex(row => row.contains(handle))
      const over = rows.findIndex((row, index) => {
        if (index === at) return false
        const box = row.getBoundingClientRect()
        return moveEvent.clientY >= box.top && moveEvent.clientY <= box.bottom
      })
      if (over === -1) return
      preview(entry, over + offset)
      rendering = true
      await nextTick()
      rendering = false
    }
    const onEnd = () => {
      handle.removeEventListener('pointermove', onMove)
      handle.removeEventListener('pointerup', onEnd)
      handle.removeEventListener('pointercancel', onEnd)
      const to = entries.value.findIndex(candidate => candidate.id === entry.id)
      draggingId.value = null
      holding.value = false
      if (to !== from) void act(entry, () => move(entry, to))
    }
    handle.addEventListener('pointermove', onMove)
    handle.addEventListener('pointerup', onEnd)
    handle.addEventListener('pointercancel', onEnd)
  }

  return { busyId, actionError, draggingId, act, onKeyboardMove, onDragStart }
}
