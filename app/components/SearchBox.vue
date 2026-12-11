<script setup lang="ts">
import { Link, Loader2, Search, X } from 'lucide-vue-next'
import { looksLikeLink } from '~/utils/import-link'

/**
 * The one box in the header: words search the Library, a link imports it.
 * Searching lives in the Library page's URL (`?q=`), so typing anywhere else
 * takes the singer there; Enter on a link hands it to the shared importer,
 * which says plainly what it cannot take.
 */
defineProps<{ size?: 'sm' | 'md' }>()

const { t } = useI18n()
const route = useRoute()
const importer = useImporter()

const text = ref(typeof route.query.q === 'string' ? route.query.q : '')
const isLink = computed(() => looksLikeLink(text.value))
const failed = ref(false)

// The box follows the Library's search, and empties when the singer leaves it.
watch(() => [route.path, route.query.q] as const, ([path, q]) => {
  if (path === '/library') {
    if (!isLink.value) text.value = typeof q === 'string' ? q : ''
  }
  else if (!isLink.value) {
    text.value = ''
  }
})

let searchTimer: ReturnType<typeof setTimeout> | undefined
onBeforeUnmount(() => clearTimeout(searchTimer))

function onInput() {
  failed.value = false
  if (isLink.value) return
  clearTimeout(searchTimer)
  searchTimer = setTimeout(() => {
    const q = text.value.trim() || undefined
    if (route.path === '/library') {
      // A new search starts from its first page.
      void navigateTo({ path: '/library', query: { ...route.query, q, page: undefined } }, { replace: true })
    }
    else if (q) {
      void navigateTo({ path: '/library', query: { q } })
    }
  }, 200)
}

async function onSubmit() {
  if (!isLink.value) {
    onInput()
    return
  }
  failed.value = false
  if (await importer.importLink(text.value.trim())) {
    text.value = ''
    if (route.path !== '/library') await navigateTo('/library')
  }
  else {
    failed.value = true
  }
}

function clear() {
  text.value = ''
  failed.value = false
  onInput()
}
</script>

<template>
  <form
    role="search"
    class="relative min-w-0"
    novalidate
    @submit.prevent="onSubmit"
  >
    <component
      :is="isLink ? Link : Search"
      class="pointer-events-none absolute left-3.5 top-1/2 size-4 -translate-y-1/2 text-text-muted"
      aria-hidden="true"
    />
    <input
      v-model="text"
      type="search"
      autocomplete="off"
      spellcheck="false"
      enterkeyhint="go"
      :placeholder="t('nav.searchOrPaste')"
      :aria-label="t('nav.searchLabel')"
      class="w-full appearance-none rounded-pill bg-surface pl-10 pr-10 text-sm text-text shadow-[var(--shadow-inset-border)] outline-none placeholder:text-text-muted focus:shadow-[var(--shadow-inset-border),0_0_0_2px_var(--color-text)] [&::-webkit-search-cancel-button]:hidden"
      :class="size === 'sm' ? 'h-8' : 'h-[42px]'"
      @input="onInput"
      @keydown.escape="clear"
    >
    <Loader2
      v-if="importer.importingLink.value"
      class="absolute right-3 top-1/2 size-4 -translate-y-1/2 animate-spin text-text-muted"
    />
    <button
      v-else-if="text"
      type="button"
      class="absolute right-1 top-1/2 flex size-8 -translate-y-1/2 items-center justify-center rounded-full text-text-muted hover:text-text"
      :aria-label="t('library.clearSearch')"
      @click="clear"
    >
      <X class="size-4" />
    </button>

    <!-- What Enter will do with a link, and why it did not. -->
    <div
      v-if="isLink && (failed || !importer.importingLink.value)"
      class="absolute left-0 right-0 top-full z-50 mt-2 rounded-[14px] bg-card p-3 text-left text-sm shadow-[var(--shadow-heavy)]"
      role="status"
    >
      <ErrorMessage
        v-if="failed"
        :error="importer.error.value"
      />
      <p
        v-else
        class="font-bold text-text"
      >
        {{ t('nav.enterToImport') }}
      </p>
    </div>
  </form>
</template>
