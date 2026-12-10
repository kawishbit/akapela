<script setup lang="ts">
import { ChevronsUp, GripVertical, Loader2, Mic2, Pencil, Trash2, XCircle } from 'lucide-vue-next'
import type { QueueEntryWithTrack } from '~~/server/lib/queue'

/**
 * One Queue Entry in Tonight's Next up: who is singing, what, and the ways to
 * change it. Who is up now is drawn on the stage instead, not as a row.
 *
 * The handle is how an entry moves: dragged with a finger or a mouse (the
 * page does the dragging, since it needs every row), or focused and moved
 * with the arrow keys, so reordering is never mouse-only.
 */
const props = defineProps<{
  entry: QueueEntryWithTrack
  index: number
  count: number
  busy: boolean
  dragging?: boolean
}>()
const emit = defineEmits<{
  'remove': []
  'play-next': []
  'rename': [singerName: string]
  'move': [index: number]
  'drag-start': [event: PointerEvent]
  'sing': []
}>()

const { t } = useI18n()

/** The entry as a label reads it: the Track, and who is singing it when someone said. */
const entryName = computed(() => props.entry.singerName
  ? t('queueRow.entryFor', { title: props.entry.track.title, name: props.entry.singerName })
  : props.entry.track.title)

function onHandleKeydown(event: KeyboardEvent) {
  if (event.key === 'ArrowUp' && props.index > 0) {
    event.preventDefault()
    emit('move', props.index - 1)
  }
  else if (event.key === 'ArrowDown' && props.index < props.count - 1) {
    event.preventDefault()
    emit('move', props.index + 1)
  }
}

/** Editing the singer's name in place, for the typo or the person who arrived. */
const editing = ref(false)
const draft = ref('')
const nameInput = ref<HTMLInputElement | null>(null)

async function startEditing() {
  draft.value = props.entry.singerName ?? ''
  editing.value = true
  await nextTick()
  nameInput.value?.select()
}

function finishEditing(save: boolean) {
  if (!editing.value) return
  editing.value = false
  if (save && draft.value.trim() !== (props.entry.singerName ?? '')) emit('rename', draft.value)
}
</script>

<template>
  <li
    class="group flex items-center gap-2 rounded-[14px] p-1.5 transition sm:gap-3"
    :class="dragging ? 'relative z-10 bg-card shadow-[var(--shadow-heavy)]' : 'hover:bg-card/70'"
  >
    <button
      type="button"
      :data-queue-handle="entry.id"
      class="flex size-9 shrink-0 cursor-grab touch-none items-center justify-center rounded-full text-text-muted transition hover:bg-card hover:text-text active:cursor-grabbing"
      :aria-label="t('queueRow.move', { entry: entryName, position: index + 1, count })"
      @pointerdown="emit('drag-start', $event)"
      @keydown="onHandleKeydown"
    >
      <GripVertical class="size-4" />
    </button>

    <SingerAvatar
      :name="entry.singerName"
      :size="40"
    />

    <div class="min-w-0 flex-1">
      <input
        v-if="editing"
        ref="nameInput"
        v-model="draft"
        type="text"
        maxlength="80"
        autocomplete="off"
        :placeholder="t('queueRow.whoPlaceholder')"
        class="w-full max-w-48 appearance-none rounded-pill bg-ground px-3 py-1 text-sm text-text shadow-[var(--shadow-inset-border)] outline-none focus:shadow-[var(--shadow-inset-border),0_0_0_2px_var(--color-text)]"
        :aria-label="t('queueRow.whoLabel', { title: entry.track.title })"
        @keydown.enter.prevent="finishEditing(true)"
        @keydown.escape.prevent="finishEditing(false)"
        @blur="finishEditing(true)"
      >
      <button
        v-else
        type="button"
        class="group/name -ml-1 inline-flex max-w-full items-center gap-1.5 rounded-pill px-1 text-base transition hover:text-text"
        :class="entry.singerName ? 'font-bold text-text' : 'text-text-muted'"
        :aria-label="entry.singerName
          ? t('queueRow.rename', { name: entry.singerName })
          : t('queueRow.addWho', { title: entry.track.title })"
        @click="startEditing"
      >
        <span class="truncate">{{ entry.singerName ?? t('queueRow.addName') }}</span>
        <Pencil class="size-3 shrink-0 opacity-0 transition group-hover/name:opacity-100 group-focus-visible/name:opacity-100" />
      </button>
      <p
        class="truncate text-sm text-text-muted"
        :title="entry.track.title"
      >
        {{ entry.track.title }}
      </p>
      <!-- Queued before its Stems exist: honest about it, without blocking
           anyone. The same percentage the Jobs page shows. -->
      <p
        v-if="entry.track.separationState === 'separating'"
        class="flex items-center gap-1.5 text-xs font-bold text-text-muted"
      >
        <Loader2 class="size-3 shrink-0 animate-spin text-accent-text" />
        {{ t('queueRow.separating', { progress: entry.track.separationProgress ?? 0 }) }}
      </p>
      <p
        v-else-if="entry.track.separationState === 'failed'"
        class="flex items-center gap-1.5 text-xs font-bold text-negative"
      >
        <XCircle class="size-3 shrink-0" />
        {{ t('queueRow.separationFailed') }}
      </p>
    </div>

    <!-- Out of the way until the row is pointed at, on a screen with a pointer. -->
    <div class="flex shrink-0 items-center transition sm:opacity-0 sm:focus-within:opacity-100 sm:group-hover:opacity-100">
      <button
        type="button"
        class="flex size-9 items-center justify-center rounded-full text-text-muted transition hover:bg-card hover:text-text disabled:opacity-60"
        :disabled="busy"
        :aria-label="t('queueRow.sing', { entry: entryName })"
        :title="t('common.sing')"
        @click="emit('sing')"
      >
        <Mic2 class="size-4" />
      </button>
      <button
        v-if="index > 0"
        type="button"
        class="flex size-9 items-center justify-center rounded-full text-text-muted transition hover:bg-card hover:text-text disabled:opacity-60"
        :disabled="busy"
        :aria-label="t('queueRow.playNext', { entry: entryName })"
        :title="t('queueRow.playNextShort')"
        @click="emit('play-next')"
      >
        <ChevronsUp class="size-4" />
      </button>
      <button
        type="button"
        class="flex size-9 items-center justify-center rounded-full text-text-muted transition hover:bg-card hover:text-negative disabled:opacity-60"
        :disabled="busy"
        :aria-label="t('queueRow.remove', { entry: entryName })"
        :title="t('queueRow.removeShort')"
        @click="emit('remove')"
      >
        <Trash2 class="size-4" />
      </button>
    </div>
  </li>
</template>
