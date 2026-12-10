<script setup lang="ts">
import { Activity, Library, Users } from 'lucide-vue-next'

/** Tonight, the Library and Jobs along the bottom of a phone, where a thumb reaches them. */
const { t } = useI18n()
const { tabs } = useNavTabs()
</script>

<template>
  <nav
    class="fixed inset-x-0 bottom-0 z-20 grid grid-cols-3 border-t border-border bg-surface/95 backdrop-blur sm:hidden"
    style="padding-bottom: env(safe-area-inset-bottom)"
    :aria-label="t('nav.main')"
  >
    <NuxtLink
      v-for="tab in tabs"
      :key="tab.to"
      :to="tab.to"
      class="relative flex h-16 flex-col items-center justify-center gap-1 text-[11px] font-bold transition"
      :class="tab.active ? 'text-text' : 'text-text-muted'"
      :aria-current="tab.active ? 'page' : undefined"
      :aria-label="tab.label"
    >
      <span class="relative">
        <component
          :is="{ tonight: Users, library: Library, jobs: Activity }[tab.id]"
          class="size-6"
          :class="{ 'text-accent-text': tab.active }"
          aria-hidden="true"
        />
        <span
          v-if="tab.badge"
          class="absolute -right-3 -top-1.5 flex size-[18px] items-center justify-center rounded-full text-[10px] font-extrabold leading-none"
          :class="tab.id === 'jobs' ? 'bg-accent text-accent-ink' : 'bg-violet text-white'"
          aria-hidden="true"
        >{{ tab.badge }}</span>
      </span>
      <span aria-hidden="true">{{ tab.name }}</span>
    </NuxtLink>
  </nav>
</template>
