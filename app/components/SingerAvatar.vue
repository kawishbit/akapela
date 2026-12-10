<script setup lang="ts">
import { Mic2 } from 'lucide-vue-next'
import { singerHue, singerInitial } from '~/utils/singer'

/** A singer as a coloured initial; a microphone when nobody said who is singing. */
withDefaults(defineProps<{ name: string | null, size?: number }>(), { size: 32 })
</script>

<template>
  <span
    class="flex shrink-0 items-center justify-center rounded-full font-extrabold leading-none text-white"
    :class="name ? '' : 'bg-card-alt text-text-muted'"
    :style="{
      width: `${size}px`,
      height: `${size}px`,
      fontSize: `${Math.round(size * 0.42)}px`,
      backgroundColor: name ? `hsl(${singerHue(name)} 62% 46%)` : undefined,
    }"
    aria-hidden="true"
  >
    <template v-if="name">{{ singerInitial(name) }}</template>
    <Mic2
      v-else
      :style="{ width: `${Math.round(size * 0.45)}px`, height: `${Math.round(size * 0.45)}px` }"
    />
  </span>
</template>
