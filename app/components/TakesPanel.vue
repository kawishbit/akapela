<script setup lang="ts">
import { Disc3, Loader2, Play, Trash2 } from 'lucide-vue-next'
import type { TrackDetail } from '~~/server/lib/tracks'
import { toMixRequest } from '~~/shared/mix'
import type { ErrorText } from '~/utils/errors'

const props = defineProps<{ track: TrackDetail }>()
const emit = defineEmits<{ changed: [] }>()

const { t, locale } = useI18n()

const deletingId = ref<string | null>(null)
const pendingDeleteId = ref<string | null>(null)
const renderingId = ref<string | null>(null)
const actionError = ref<ErrorText | null>(null)

function mixesFor(takeId: string) {
  return props.track.mixes.filter(mix => mix.takeId === takeId)
}

async function confirmDelete() {
  const takeId = pendingDeleteId.value
  if (!takeId) return
  deletingId.value = takeId
  actionError.value = null
  try {
    await $fetch(`/api/tracks/${props.track.id}/takes/${takeId}`, { method: 'DELETE' })
    pendingDeleteId.value = null
    emit('changed')
  }
  catch (error) {
    actionError.value = describeError(error, t)
  }
  finally {
    deletingId.value = null
  }
}

/** One-tap render (story 68): a fresh Mix using exactly what the Take is already saved with. */
async function render(take: TrackDetail['takes'][number]) {
  renderingId.value = take.id
  actionError.value = null
  try {
    await $fetch(`/api/tracks/${props.track.id}/takes/${take.id}/mixes`, {
      method: 'POST',
      body: toMixRequest({
        ...take.adjustments,
        backingSource: take.backingSource,
        stemLevels: take.stemLevels,
        latencyNudgeMs: take.latencyNudgeMs,
        vocalGain: take.vocalGain,
        backingGain: take.backingGain,
      }, false),
    })
    emit('changed')
  }
  catch (error) {
    actionError.value = describeError(error, t)
  }
  finally {
    renderingId.value = null
  }
}
</script>

<template>
  <section class="rounded-[18px] bg-surface p-5">
    <h2 class="flex items-center justify-between text-[17px] font-extrabold tracking-tight text-text">
      {{ t('takesPanel.heading') }}
      <span
        v-if="track.takes.length"
        class="text-[13px] font-bold text-text-muted"
      >{{ track.takes.length }}</span>
    </h2>

    <p
      v-if="track.takes.length === 0"
      class="mt-3 text-sm text-text-muted"
    >
      {{ t('takesPanel.empty') }}
    </p>

    <ul
      v-else
      class="mt-2"
    >
      <li
        v-for="(take, index) in track.takes"
        :key="take.id"
        class="border-t border-border py-2.5 first:border-t-0"
      >
        <div class="flex items-center gap-3">
          <NuxtLink
            :to="`/tracks/${track.id}/takes/${take.id}`"
            class="flex size-9 shrink-0 items-center justify-center rounded-full bg-card text-text transition hover:bg-card-alt"
            :aria-label="t('takesPanel.open', { number: track.takes.length - index })"
          >
            <Play
              class="size-3.5 translate-x-px"
              fill="currentColor"
            />
          </NuxtLink>
          <NuxtLink
            :to="`/tracks/${track.id}/takes/${take.id}`"
            class="min-w-0 shrink-0 rounded-[6px] outline-none focus-visible:ring-2 focus-visible:ring-text"
          >
            <p class="truncate text-sm font-bold">
              {{ t('takesPanel.name', { number: track.takes.length - index }) }}
            </p>
            <p class="truncate text-xs text-text-muted">
              <time
                :datetime="new Date(take.createdAt).toISOString()"
                :title="formatDate(take.createdAt, locale)"
              >{{ formatShortDate(take.createdAt, locale) }}</time> · {{ formatDuration(take.durationMs) }}
            </p>
          </NuxtLink>
          <TakeSpan
            class="min-w-10 flex-1"
            :start-ms="take.startPositionMs"
            :duration-ms="take.durationMs"
            :song-ms="track.durationMs"
            :seed="take.id"
          />
          <button
            type="button"
            class="flex size-8 shrink-0 items-center justify-center rounded-full text-text-muted transition hover:bg-card hover:text-text disabled:opacity-60"
            :disabled="renderingId === take.id"
            :aria-label="t('takesPanel.renderLabel', { date: formatDate(take.createdAt, locale) })"
            :title="t('takesPanel.render')"
            @click="render(take)"
          >
            <Loader2
              v-if="renderingId === take.id"
              class="size-4 animate-spin"
            />
            <Disc3
              v-else
              class="size-4"
            />
          </button>
          <button
            type="button"
            class="flex size-8 shrink-0 items-center justify-center rounded-full text-text-muted transition hover:text-negative disabled:opacity-60"
            :disabled="deletingId === take.id"
            :aria-label="t('takesPanel.deleteLabel', { date: formatDate(take.createdAt, locale) })"
            :title="t('takesPanel.delete')"
            @click="pendingDeleteId = take.id"
          >
            <Loader2
              v-if="deletingId === take.id"
              class="size-4 animate-spin"
            />
            <Trash2
              v-else
              class="size-4"
            />
          </button>
        </div>

        <MixList
          v-if="mixesFor(take.id).length > 0"
          class="mt-2 pl-12"
          compact
          :track-id="track.id"
          :take="take"
          :mixes="mixesFor(take.id)"
          @changed="emit('changed')"
        />
      </li>
    </ul>

    <ErrorMessage
      class="mt-3"
      :error="actionError"
    />

    <ConfirmDialog
      :open="pendingDeleteId !== null"
      :title="t('takesPanel.deleteTitle')"
      :message="t('takesPanel.deleteMessage')"
      :confirm-label="t('takesPanel.delete')"
      :busy="deletingId !== null"
      @confirm="confirmDelete"
      @cancel="pendingDeleteId = null"
    />
  </section>
</template>
