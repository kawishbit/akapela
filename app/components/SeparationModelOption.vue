<script setup lang="ts">
import { SEPARATION_RATING_MAX, type SeparationModelName } from '~~/server/lib/separators/models'
import { separationModelAvailability, separationModelGuide } from '~/utils/separation'

/**
 * What one Separation Model's option says, in Settings and in Separate again
 * alike: what it is for, how fast it is and how much of the voice it removes,
 * and when to pick it. The button around it is the caller's.
 */
const props = defineProps<{
  model: { name: SeparationModelName, downloaded: boolean, downloadBytes: number }
  /** Shown on the inverted ground of the chosen option. */
  selected?: boolean
}>()

const { t, locale } = useI18n()
const guide = computed(() => separationModelGuide(props.model.name, t))
const muted = computed(() => props.selected ? 'text-ground/80' : 'text-text-muted')

const ratings = computed(() => [
  { key: 'speed', value: guide.value.speed },
  { key: 'vocalRemoval', value: guide.value.vocalRemoval },
] as const)

function dots(value: number): string {
  return '●'.repeat(value) + '○'.repeat(SEPARATION_RATING_MAX - value)
}
</script>

<template>
  <span class="flex w-full items-baseline justify-between gap-3">
    <span class="flex flex-wrap items-baseline gap-x-2">
      <span class="text-sm font-bold">{{ guide.label }}</span>
      <span
        class="text-xs"
        :class="muted"
      >{{ model.name }}</span>
      <span
        v-if="guide.recommended"
        class="text-xs font-bold uppercase tracking-[1.4px]"
        :class="selected ? 'text-ground' : 'text-accent'"
      >{{ t('separationModels.recommended') }}</span>
    </span>
    <span
      class="shrink-0 text-xs"
      :class="muted"
    >{{ separationModelAvailability(model, t, locale) }}</span>
  </span>
  <span
    class="flex flex-wrap gap-x-4 text-xs"
    :class="muted"
  >
    <span
      v-for="rating in ratings"
      :key="rating.key"
    >
      <span class="sr-only">{{ t(`separationModels.${rating.key}Rating`, { value: rating.value, max: SEPARATION_RATING_MAX }) }}</span>
      <span aria-hidden="true">{{ t(`separationModels.${rating.key}`) }} {{ dots(rating.value) }}</span>
    </span>
  </span>
  <span
    class="text-sm"
    :class="muted"
  >{{ guide.pickIf }}</span>
</template>
