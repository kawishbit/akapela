<script setup lang="ts">
import type { SeparationModelName } from '~~/server/lib/separators/models'

/**
 * What one Separation Model's option says, inside the button that picks it:
 * the friendly label with the untranslated name beside it, the Speed and
 * Vocal removal scales, and when to pick it. Settings and Separate again both
 * show it, so a model is explained the same way in either place.
 */
const props = defineProps<{
  model: { name: SeparationModelName, downloaded: boolean, downloadBytes: number }
  /** The option is drawn inverted, as the chosen one in Settings is. */
  selected?: boolean
}>()

const { t, locale } = useI18n()

const explained = computed(() => separationModelExplanation(props.model.name, t))
const muted = computed(() => (props.selected ? 'text-ground/80' : 'text-text-muted'))

const scales = computed(() => [
  { label: t('separationModels.speed'), value: explained.value.speed },
  { label: t('separationModels.vocalRemoval'), value: explained.value.vocalRemoval },
])
</script>

<template>
  <span class="flex w-full flex-col gap-1">
    <span class="flex w-full items-baseline justify-between gap-3">
      <span class="flex min-w-0 flex-wrap items-baseline gap-x-2 gap-y-1">
        <span class="text-sm font-bold">{{ explained.label }}</span>
        <span
          class="text-xs"
          :class="muted"
        >{{ explained.technicalName }}</span>
        <span
          v-if="explained.recommended"
          class="self-center rounded-pill px-2 py-0.5 text-[11px] font-bold leading-none"
          :class="selected ? 'bg-ground/15 text-ground' : 'bg-accent text-accent-ink'"
        >{{ t('separationModels.recommended') }}</span>
      </span>
      <span
        class="shrink-0 text-xs"
        :class="muted"
      >{{ separationModelAvailability(model, t, locale) }}</span>
    </span>

    <span
      class="flex flex-wrap gap-x-4 gap-y-1 text-xs"
      :class="muted"
    >
      <span
        v-for="scale in scales"
        :key="scale.label"
        class="inline-flex items-center gap-1.5"
        role="img"
        :aria-label="t('separationModels.scale', { label: scale.label, value: scale.value })"
      >
        <span aria-hidden="true">{{ scale.label }}</span>
        <span
          class="inline-flex gap-0.5"
          aria-hidden="true"
        >
          <span
            v-for="dot in 3"
            :key="dot"
            class="size-1.5 rounded-full"
            :class="dot <= scale.value ? (selected ? 'bg-ground' : 'bg-text') : (selected ? 'bg-ground/30' : 'bg-text/25')"
          />
        </span>
      </span>
    </span>

    <span
      class="text-sm"
      :class="muted"
    >{{ explained.pickIf }}</span>
  </span>
</template>
