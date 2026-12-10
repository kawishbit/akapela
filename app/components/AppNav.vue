<script setup lang="ts">
import { Activity, Library, Plus, Settings, Users } from 'lucide-vue-next'

/**
 * The way around Akapela: Tonight, the Library and Jobs as tabs, the one
 * search-or-paste box, Import, and Settings. Drawn inside the title bar where
 * Akapela has one (`TitleBar.vue`) and as the page header in a browser tab
 * (`AppHeader.vue`). On a phone the tabs move to the bottom (`MobileTabs.vue`).
 */
const props = withDefaults(defineProps<{ size?: 'sm' | 'md' }>(), { size: 'md' })

const { t } = useI18n()
const { tabs } = useNavTabs()
const importer = useImporter()

const small = computed(() => props.size === 'sm')
</script>

<template>
  <div
    class="flex min-w-0 flex-1 items-center"
    :class="small ? 'gap-2' : 'gap-3'"
  >
    <nav
      class="hidden shrink-0 items-center gap-1 rounded-pill bg-surface p-1 sm:flex"
      :aria-label="t('nav.main')"
    >
      <NuxtLink
        v-for="tab in tabs"
        :key="tab.to"
        :to="tab.to"
        class="flex items-center gap-2 rounded-pill font-bold transition"
        :class="[
          small ? 'h-7 px-3 text-xs' : 'h-9 px-4 text-sm',
          tab.active ? 'bg-card text-text' : 'text-text-muted hover:text-text',
        ]"
        :aria-current="tab.active ? 'page' : undefined"
        :aria-label="tab.label"
      >
        <component
          :is="{ tonight: Users, library: Library, jobs: Activity }[tab.id]"
          class="size-4 shrink-0"
          :class="{ 'text-accent-text': tab.active }"
          aria-hidden="true"
        />
        <span aria-hidden="true">{{ tab.name }}</span>
        <span
          v-if="tab.badge"
          class="flex size-5 shrink-0 items-center justify-center rounded-full text-[11px] font-extrabold leading-none"
          :class="tab.id === 'jobs' ? 'bg-accent text-accent-ink' : 'bg-violet text-white'"
          aria-hidden="true"
        >{{ tab.badge }}</span>
      </NuxtLink>
    </nav>

    <SearchBox
      class="ml-auto w-full max-w-96 flex-1"
      :size="size"
    />

    <button
      type="button"
      class="inline-flex shrink-0 items-center gap-1.5 rounded-pill bg-accent font-bold text-accent-ink shadow-glow transition hover:brightness-110"
      :class="small ? 'h-8 px-3 text-xs' : 'h-10 px-4 text-sm'"
      :aria-label="t('nav.import')"
      @click="importer.open()"
    >
      <Plus class="size-4" />
      <span class="hidden md:inline">{{ t('nav.import') }}</span>
    </button>

    <NuxtLink
      to="/settings"
      class="flex shrink-0 items-center justify-center rounded-full text-text-muted transition hover:bg-surface-mid hover:text-text"
      :class="small ? 'size-8' : 'size-10'"
      :aria-label="t('nav.settings')"
      active-class="bg-surface-mid text-text"
    >
      <Settings class="size-5" />
    </NuxtLink>
  </div>
</template>
