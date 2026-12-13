<script setup lang="ts">
import { ChevronLeft, ChevronRight, Copy, Minus, Square, X } from 'lucide-vue-next'

/**
 * Akapela's own title bar, replacing the OS default the way Spotify's does.
 * Drawn in two windows (`useTitleBar()`), and absent in a browser tab, which
 * keeps its own chrome.
 *
 * In the Desktop App (`desktop/src/titlebar.ts`), macOS keeps its native
 * traffic lights, inset into this strip rather than sitting above it, so this
 * bar only reserves the draggable space around them on the left. Everywhere
 * else the window has no frame at all, so the right end of this bar draws
 * minimize/maximize/close itself.
 *
 * Between the two ends sits Akapela's own navigation (`AppNav.vue`): the
 * tabs, the search-or-paste box, Import and Settings, so the bar is the header
 * rather than a strip above it.
 *
 * In the installed PWA the browser keeps its own window controls — a page
 * cannot remove them — and lays them over whichever end of this strip the OS
 * puts them at. `env(titlebar-area-*)` says where the rest is, so the bar pads
 * that end clear and takes the overlay's height, which the browser fixes and
 * which is shorter than the Desktop App's; the buttons shrink to fit it.
 */
const { t } = useI18n()
const { platform, maximized, minimizeWindow, toggleMaximizeWindow, closeWindow, showAppMenu } = useDesktop()
const { mode } = useTitleBar()
const { canGoBack, canGoForward, back, forward } = useNavigationHistory()

const isMac = computed(() => platform.value === 'darwin')
const overlay = computed(() => mode.value === 'overlay')
const navButton = computed(() => overlay.value ? 'size-7' : 'size-8')

/**
 * A frameless window on Windows and Linux has no menu bar, so the logo opens
 * the application menu (`desktop/src/menu.ts`) instead of going Home — Tonight, the
 * first tab beside it, is Home. macOS keeps the menu in the system menu bar,
 * and a browser has no application menu to open, so both keep the link.
 */
const logoOpensMenu = computed(() => mode.value === 'desktop' && !isMac.value)

function openAppMenu(event: MouseEvent) {
  const logo = (event.currentTarget as HTMLElement).getBoundingClientRect()
  void showAppMenu(logo.left, logo.bottom + 4)
}
</script>

<template>
  <div
    v-if="mode"
    class="z-50 flex shrink-0 select-none items-center bg-ground [-webkit-app-region:drag] [app-region:drag]"
    :class="overlay
      ? 'titlebar-overlay'
      : ['h-[72px]', isMac ? 'pl-24 pr-6' : 'pl-6']"
  >
    <div
      class="flex h-full items-center [-webkit-app-region:no-drag] [app-region:no-drag]"
      :class="overlay ? 'gap-1.5' : 'gap-2'"
    >
      <button
        v-if="logoOpensMenu"
        type="button"
        class="mr-4 shrink-0 rounded-[8px] transition hover:brightness-110"
        :aria-label="t('titleBar.menu')"
        aria-haspopup="menu"
        @click="openAppMenu"
      >
        <img
          src="/logo.svg"
          alt=""
          class="size-8 rounded-[8px] shadow-glow"
        >
      </button>
      <NuxtLink
        v-else
        to="/"
        class="shrink-0"
        :class="overlay ? 'mr-3' : 'mr-4'"
        :aria-label="t('nav.home')"
      >
        <img
          src="/logo.svg"
          alt=""
          class="shadow-glow"
          :class="overlay ? 'size-6 rounded-[6px]' : 'size-8 rounded-[8px]'"
        >
      </NuxtLink>
      <button
        type="button"
        class="flex items-center justify-center rounded-full bg-surface-mid text-text transition hover:bg-card disabled:opacity-40 disabled:hover:bg-surface-mid"
        :class="navButton"
        :disabled="!canGoBack"
        :aria-label="t('titleBar.back')"
        @click="back"
      >
        <ChevronLeft class="size-4" />
      </button>
      <button
        type="button"
        class="flex items-center justify-center rounded-full bg-surface-mid text-text transition hover:bg-card disabled:opacity-40 disabled:hover:bg-surface-mid"
        :class="navButton"
        :disabled="!canGoForward"
        :aria-label="t('titleBar.forward')"
        @click="forward"
      >
        <ChevronRight class="size-4" />
      </button>
    </div>

    <!-- The space either side of the navigation stays draggable; only the controls themselves opt out. -->
    <div
      class="ml-4 flex min-w-0 flex-1 items-center [&_a]:[-webkit-app-region:no-drag] [&_a]:[app-region:no-drag] [&_button]:[-webkit-app-region:no-drag] [&_button]:[app-region:no-drag] [&_form]:[-webkit-app-region:no-drag] [&_form]:[app-region:no-drag]"
    >
      <AppNav :size="overlay ? 'sm' : 'md'" />
    </div>

    <div
      v-if="mode === 'desktop' && !isMac"
      class="ml-2 flex h-full items-stretch [-webkit-app-region:no-drag]"
    >
      <button
        type="button"
        class="flex w-12 items-center justify-center text-text-muted transition hover:bg-surface-mid hover:text-text"
        :aria-label="t('titleBar.minimize')"
        @click="minimizeWindow"
      >
        <Minus class="size-5" />
      </button>
      <button
        type="button"
        class="flex w-12 items-center justify-center text-text-muted transition hover:bg-surface-mid hover:text-text"
        :aria-label="maximized ? t('titleBar.restore') : t('titleBar.maximize')"
        @click="toggleMaximizeWindow"
      >
        <Copy
          v-if="maximized"
          class="size-4 -scale-x-100"
        />
        <Square
          v-else
          class="size-4"
        />
      </button>
      <button
        type="button"
        class="flex w-12 items-center justify-center text-text-muted transition hover:bg-negative hover:text-white"
        :aria-label="t('titleBar.close')"
        @click="closeWindow"
      >
        <X class="size-5" />
      </button>
    </div>
  </div>
</template>

<style scoped>
/*
 * The strip the browser leaves the page, between its own controls: Windows
 * and Linux put them on the right, macOS on the left, and these cover both.
 * The fallbacks only matter for the instant before the overlay reports in.
 */
.titlebar-overlay {
  height: env(titlebar-area-height, 2.25rem);
  padding-left: calc(env(titlebar-area-x, 0px) + 0.5rem);
  padding-right: calc(100vw - env(titlebar-area-x, 0px) - env(titlebar-area-width, 100vw) + 0.5rem);
}
</style>
