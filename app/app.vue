<script setup lang="ts">
const route = useRoute()

// The Sing page fills the screen with Lyrics and carries its own transport.
const immersive = computed(() => route.meta.immersive === true)
const showPlayerBar = computed(() => !immersive.value && route.meta.playerBar !== false)

const { t } = useI18n()
const { theme } = useTheme()
const { language } = useLanguage()
const { shown: hasTitleBar } = useTitleBar()

// Wherever Akapela draws its own title bar — the Desktop App, or the installed
// PWA with its window controls overlaid (`useTitleBar()`) — the window itself
// never scrolls. The title bar is a fixed
// row and the page scrolls inside the element below it, so the scrollbar starts
// under the bar instead of running up alongside the window controls — on every
// platform, since the bar reserves that strip everywhere (`TitleBar.vue`). A
// browser keeps its own chrome, so there the wrapper is `display: contents` and
// the document scrolls exactly as it always has.
const scroller = useTemplateRef<HTMLElement>('scroller')

/**
 * Dropping audio files anywhere on the window imports them, through the same
 * importer the Import button uses (`useImporter`). Not on the Sing screen,
 * where a stray drop mid-song would be a surprise.
 */
const importer = useImporter()
const dragging = ref(false)
let dragDepth = 0

function onDragEnter(event: DragEvent) {
  if (immersive.value || !event.dataTransfer?.types.includes('Files')) return
  dragDepth++
  dragging.value = true
}

function onDragLeave() {
  if (!dragging.value) return
  dragDepth = Math.max(0, dragDepth - 1)
  if (dragDepth === 0) dragging.value = false
}

async function onDrop(event: DragEvent) {
  if (!dragging.value) return
  dragDepth = 0
  dragging.value = false
  const files = Array.from(event.dataTransfer?.files ?? [])
  if (!files.length) return
  importer.dialogOpen.value = true
  // The dialog shows the upload going, and stays open to say what was refused.
  if (await importer.drop(files)) importer.close()
}

// The document scroll resets itself on navigation; an element's does not.
watch(() => route.fullPath, () => scroller.value?.scrollTo({ top: 0 }))

// The blocking script in `nuxt.config.ts` paints the right theme before this
// ever runs; this keeps the `<html>` attribute and the mobile chrome's own
// color in sync afterward, including a live system-preference change or a
// choice made on the Settings page.
useHead(() => ({
  htmlAttrs: { 'lang': language.value, 'data-theme': theme.value },
  meta: [{ name: 'theme-color', content: theme.value === 'light' ? '#f8f6fc' : '#0e0a16' }],
}))
</script>

<template>
  <div
    class="bg-ground text-text"
    :class="hasTitleBar
      ? 'flex h-dvh flex-col overflow-hidden [--page-sticky-top:1rem]'
      : 'min-h-dvh [--page-sticky-top:5.625rem]'"
    @dragenter.prevent="onDragEnter"
    @dragover.prevent
    @dragleave="onDragLeave"
    @drop.prevent="onDrop"
  >
    <TitleBar />
    <AppHeader v-if="!hasTitleBar && !immersive" />
    <div
      ref="scroller"
      :class="hasTitleBar ? 'relative min-h-0 flex-1 overflow-y-auto' : 'contents'"
    >
      <NuxtPage />
    </div>
    <PlayerBar v-if="showPlayerBar" />
    <MobileTabs v-if="!immersive" />
    <div
      v-if="dragging"
      class="pointer-events-none fixed inset-3 z-50 flex items-center justify-center rounded-[22px] border-2 border-dashed border-accent bg-ground/85"
      aria-hidden="true"
    >
      <p class="text-2xl font-black tracking-tight text-text">
        {{ t('library.dropToImport') }}
      </p>
    </div>
    <!-- App-wide dialogs have nothing to show on first paint. Rendering them
         only in the browser keeps their teleports out of the server's, which
         would otherwise pair up with the page's own dialogs in a different
         order and break hydration. -->
    <ClientOnly>
      <ImportDialog />
      <UpdatePrompt />
      <AddToQueueDialog />
      <SingChoiceDialog />
    </ClientOnly>
  </div>
</template>
