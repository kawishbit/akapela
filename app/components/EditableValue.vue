<script setup lang="ts">
/**
 * A readout on the Mixing desk that turns into a text box when clicked, so a
 * value can be typed instead of nudged a step at a time. Enter or clicking
 * away applies it, held inside the slider's range; Escape leaves it as it was.
 * The size and weight come from the caller's classes.
 */
const props = defineProps<{
  /** What the readout shows, formatted. */
  text: string
  /** The number the text box starts with, in the unit typed. */
  value: number
  min: number
  max: number
  /** Shown after the text box while typing, e.g. `%`. */
  unit?: string
  /** The setting's name, for the button's and the text box's labels. */
  name: string
  disabled?: boolean
}>()
const emit = defineEmits<{ commit: [value: number] }>()

const { t } = useI18n()
const editing = ref(false)
const draft = ref('')
const input = useTemplateRef<HTMLInputElement>('input')

async function start() {
  if (props.disabled) return
  draft.value = String(props.value)
  editing.value = true
  await nextTick()
  input.value?.focus()
  input.value?.select()
}

function commit() {
  if (!editing.value) return
  editing.value = false
  const typed = parseTypedNumber(draft.value)
  if (typed !== null) emit('commit', clampTyped(typed, props.min, props.max))
}

function cancel() {
  editing.value = false
}
</script>

<template>
  <span
    v-if="editing"
    class="inline-flex items-baseline justify-center"
  >
    <input
      ref="input"
      v-model="draft"
      type="text"
      inputmode="decimal"
      class="min-w-0 rounded-[0.25em] bg-ground px-[0.15em] text-center tabular-nums outline-none ring-2 ring-accent"
      :style="{ width: `${Math.max(draft.length, 2) + 1}ch` }"
      :aria-label="name"
      @keydown.enter.prevent="commit"
      @keydown.escape.prevent="cancel"
      @blur="commit"
    >
    <span
      v-if="unit"
      class="ml-[0.1em]"
    >{{ unit }}</span>
  </span>
  <button
    v-else
    type="button"
    class="cursor-text rounded-[0.25em] px-[0.15em] tabular-nums transition hover:bg-surface-mid disabled:cursor-default disabled:hover:bg-transparent"
    :disabled="disabled"
    :title="disabled ? undefined : t('editableValue.hint')"
    :aria-label="t('editableValue.label', { name, value: text })"
    @click="start"
  >
    {{ text }}
  </button>
</template>
