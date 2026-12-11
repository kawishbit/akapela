<script setup lang="ts">
/**
 * Where in the song a Take sits, drawn as a strip of bars the length of the
 * song: the bars the Take covers are lit, the rest are dim. The bar heights are
 * only texture — fixed per Take so the strip does not jump between renders —
 * and say nothing about loudness; the lit stretch is the information.
 */
const props = defineProps<{
  startMs: number
  durationMs: number
  /** The whole song's length; without it the strip is lit end to end. */
  songMs: number | null
  seed: string
}>()

const BARS = 40

const bars = computed(() => {
  let hash = 0
  for (const char of props.seed) hash = (hash * 31 + char.charCodeAt(0)) | 0
  const song = props.songMs && props.songMs > 0 ? props.songMs : null
  const from = song ? props.startMs / song : 0
  const to = song ? (props.startMs + props.durationMs) / song : 1
  return Array.from({ length: BARS }, (_, i) => {
    const at = (i + 0.5) / BARS
    return {
      height: 22 + Math.abs(Math.sin(i * 0.7 + (hash % 97))) * 70,
      lit: at >= from && at <= to,
    }
  })
})
</script>

<template>
  <span
    class="flex h-7 items-center gap-[2px] overflow-hidden"
    aria-hidden="true"
  >
    <i
      v-for="(bar, index) in bars"
      :key="index"
      class="min-w-px flex-1 rounded-[2px]"
      :class="bar.lit ? 'bg-violet/60' : 'bg-border'"
      :style="{ height: `${bar.height}%` }"
    />
  </span>
</template>
