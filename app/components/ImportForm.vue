<script setup lang="ts">
import { Link, Loader2, Plus, Upload } from 'lucide-vue-next'
import { UPLOAD_ACCEPT, UPLOAD_EXTENSIONS } from '~~/shared/upload'
import { playlistInVideoLink } from '~~/shared/playlist-link'

/**
 * The two ways a song comes in, side by side: paste a link, or choose files.
 * The same form on Tonight's first-run card, in the empty Library, and in the
 * Import dialog, all driven by the one shared importer (`useImporter`).
 */
const props = defineProps<{ autofocus?: boolean }>()
const emit = defineEmits<{ done: [] }>()

const { t, locale } = useI18n()
const importer = useImporter()
const id = useId()

const url = ref('')
const input = useTemplateRef<HTMLInputElement>('input')
const fileInput = useTemplateRef<HTMLInputElement>('fileInput')

/** The file types Akapela imports, listed the way the chosen Language lists alternatives. */
const formats = computed(() => new Intl.ListFormat(locale.value, { type: 'disjunction' })
  .format(UPLOAD_EXTENSIONS.map(ext => ext.toUpperCase())))

/** The playlist a pasted video link was opened from, offered in place of the one video. */
const playlistOfVideo = computed(() => playlistInVideoLink(url.value))

onMounted(() => {
  if (props.autofocus) input.value?.focus()
})

async function submit() {
  // Import stays lit and pressable with nothing pasted yet; pressing it then
  // just puts the cursor where the link goes.
  if (!url.value) {
    input.value?.focus()
    return
  }
  if (await importer.importLink(url.value)) {
    url.value = ''
    emit('done')
  }
}

async function onFilesChosen(event: Event) {
  const target = event.target as HTMLInputElement
  const files = Array.from(target.files ?? [])
  target.value = ''
  if (files.length && await importer.upload(files)) emit('done')
}
</script>

<template>
  <div class="flex flex-col gap-3">
    <form
      class="flex h-[60px] items-center gap-2.5 rounded-pill bg-ground pl-5 pr-2 shadow-[var(--shadow-inset-border)] focus-within:shadow-[var(--shadow-inset-border),0_0_0_2px_var(--color-text)]"
      :aria-label="t('library.importFromLink')"
      novalidate
      @submit.prevent="submit"
    >
      <Link
        class="size-4 shrink-0 text-text-muted"
        aria-hidden="true"
      />
      <label
        :for="`${id}-url`"
        class="sr-only"
      >{{ t('library.pasteLink') }}</label>
      <input
        :id="`${id}-url`"
        ref="input"
        v-model.trim="url"
        type="url"
        inputmode="url"
        autocomplete="off"
        spellcheck="false"
        placeholder="https://"
        class="h-full min-w-0 flex-1 appearance-none bg-transparent text-base text-text outline-none placeholder:text-text-muted"
        :aria-invalid="importer.error.value !== null"
        :aria-describedby="`${id}-hint`"
      >
      <button
        type="submit"
        class="inline-flex h-[46px] shrink-0 items-center gap-2 rounded-pill bg-accent px-6 text-[15px] font-bold text-accent-ink shadow-glow transition hover:brightness-110 disabled:opacity-60"
        :disabled="importer.importingLink.value"
      >
        <Loader2
          v-if="importer.importingLink.value"
          class="size-4 animate-spin"
        />
        <Plus
          v-else
          class="size-4"
        />
        {{ t('library.import') }}
      </button>
    </form>

    <button
      v-if="playlistOfVideo"
      type="button"
      class="inline-flex min-h-11 items-center self-start text-left text-sm font-bold text-text underline-offset-2 hover:underline"
      @click="importer.openPlaylist(playlistOfVideo)"
    >
      {{ t('library.importWholePlaylist') }}
    </button>

    <div class="flex flex-wrap items-center gap-x-3 gap-y-2">
      <button
        type="button"
        class="inline-flex h-11 items-center gap-2 rounded-pill border border-border-light px-5 text-sm font-bold text-text transition hover:border-text disabled:opacity-60"
        :disabled="importer.uploading.value"
        @click="fileInput?.click()"
      >
        <Loader2
          v-if="importer.uploading.value"
          class="size-4 animate-spin"
        />
        <Upload
          v-else
          class="size-4"
        />
        {{ t('importForm.chooseFiles') }}
      </button>
      <p
        :id="`${id}-hint`"
        class="min-w-0 text-sm text-text-muted"
      >
        {{ t('importForm.formats', { formats }) }}
      </p>
      <input
        ref="fileInput"
        type="file"
        class="sr-only"
        :accept="UPLOAD_ACCEPT"
        multiple
        tabindex="-1"
        @change="onFilesChosen"
      >
    </div>

    <ErrorMessage
      class="whitespace-pre-wrap"
      :error="importer.error.value"
    />
  </div>
</template>
