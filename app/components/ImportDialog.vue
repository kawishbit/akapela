<script setup lang="ts">
import { X } from 'lucide-vue-next'

/** The header's Import button: the same form Tonight's first-run card shows, over whatever screen is open. */
const { t } = useI18n()
const importer = useImporter()

function onKeydown(event: KeyboardEvent) {
  if (event.key === 'Escape') importer.close()
}
</script>

<template>
  <Teleport to="body">
    <div
      v-if="importer.dialogOpen.value"
      class="fixed inset-0 z-40 flex items-end justify-center bg-black/70 p-4 sm:items-center"
      role="presentation"
      @click.self="importer.close()"
      @keydown="onKeydown"
    >
      <section
        class="w-full max-w-xl rounded-[20px] bg-surface p-6 shadow-[var(--shadow-heavy)] sm:p-7"
        role="dialog"
        aria-modal="true"
        aria-labelledby="import-dialog-title"
      >
        <div class="mb-1 flex items-start justify-between gap-4">
          <h2
            id="import-dialog-title"
            class="text-2xl font-black tracking-tight"
          >
            {{ t('importDialog.title') }}
          </h2>
          <button
            type="button"
            class="-mr-2 -mt-1 flex size-10 shrink-0 items-center justify-center rounded-full text-text-muted transition hover:bg-surface-mid hover:text-text"
            :aria-label="t('importDialog.close')"
            @click="importer.close()"
          >
            <X class="size-5" />
          </button>
        </div>
        <p class="mb-5 text-sm text-text-muted">
          {{ t('library.pasteLink') }}
        </p>
        <ImportForm
          autofocus
          @done="importer.close()"
        />
      </section>
    </div>
  </Teleport>
</template>
