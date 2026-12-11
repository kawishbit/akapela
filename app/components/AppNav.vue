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
    :class="small ? 'gap-2' : 'gap-4'"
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
          small ? 'h-7 px-2.5 text-xs lg:px-3' : 'h-[38px] px-3.5 text-sm lg:px-[18px]',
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
        <!-- Below lg the bar has no room for the names beside the search box, Import and
             (in the Desktop App) the window controls; the icons and badges carry it. -->
        <span
          class="hidden lg:inline"
          aria-hidden="true"
        >{{ tab.name }}</span>
        <span
          v-if="tab.badge"
          class="flex size-5 shrink-0 items-center justify-center rounded-full text-[11px] font-extrabold leading-none"
          :class="tab.id === 'jobs' ? 'bg-accent text-accent-ink' : 'bg-violet text-white'"
          aria-hidden="true"
        >{{ tab.badge }}</span>
      </NuxtLink>
    </nav>

    <SearchBox
      class="ml-auto w-full min-w-32 max-w-96 flex-1"
      :size="size"
    />

    <button
      type="button"
      class="inline-flex shrink-0 items-center rounded-pill bg-accent font-bold text-accent-ink shadow-glow transition hover:brightness-110"
      :class="small ? 'h-8 gap-1.5 px-2 text-xs lg:px-3' : 'h-[42px] gap-2 px-3.5 text-sm lg:px-5'"
      :aria-label="t('nav.import')"
      @click="importer.open()"
    >
      <Plus class="size-4" />
      <span class="hidden lg:inline">{{ t('nav.import') }}</span>
    </button>

    <NuxtLink
      to="/settings"
      class="flex shrink-0 items-center justify-center rounded-full text-text-muted transition hover:bg-surface-mid hover:text-text"
      :class="small ? 'size-8' : 'size-[42px]'"
      :aria-label="t('nav.settings')"
      active-class="bg-surface-mid text-text"
    >
      <Settings class="size-5" />
    </NuxtLink>
  </div>
</template>
