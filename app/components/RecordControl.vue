<script setup lang="ts">
import { AlertCircle, CheckCircle2, Headphones, Loader2, Mic, RotateCcw, Settings2, Square, X } from 'lucide-vue-next'

/**
 * Owned by the Sing page, which needs `state.phase` too, to know when to hide the regular transport.
 *
 * The record button is the centrepiece of the Sing screen's controls, and
 * while a Take is recording its ring is the microphone level. Whatever the
 * page puts in the `before` and `after` slots sits either side of it, so the
 * play button and the rest of the transport share its row.
 */
const props = defineProps<{ recorder: ReturnType<typeof useTakeRecorder> }>()
defineSlots<{ before?: () => unknown, after?: () => unknown }>()
const recorder = props.recorder
const state = recorder.state

const { t } = useI18n()

function deviceLabel(device: MediaDeviceInfo, index: number): string {
  return device.label || t('record.microphoneN', { n: index + 1 })
}

function onSelectDevice(event: Event) {
  recorder.selectDevice((event.target as HTMLSelectElement).value)
}

/** A rough 0-1 read for the meter bar; peak moves it, RMS keeps it from looking silent between peaks. */
const meterFraction = computed(() => Math.min(1, Math.max(state.value.levelPeak, state.value.levelRms * 1.4)))

/** The ring around Stop: the level, red all the way round only when it is about to clip. */
const ringStyle = computed(() => {
  const degrees = Math.round(meterFraction.value * 360)
  return { background: `conic-gradient(var(--color-rec) ${degrees}deg, color-mix(in srgb, var(--color-rec) 22%, transparent) ${degrees}deg)` }
})
</script>

<template>
  <div class="flex w-full max-w-3xl flex-col items-center gap-3">
    <!-- Not yet allowed to use the microphone. -->
    <template v-if="state.permission !== 'granted'">
      <div class="flex items-center justify-center gap-5 sm:gap-8">
        <slot name="before" />
        <button
          type="button"
          class="inline-flex h-14 items-center gap-2 rounded-pill bg-card px-6 text-sm font-bold text-text transition hover:bg-card-alt disabled:opacity-60"
          :disabled="state.permission === 'requesting'"
          @click="recorder.enableMicrophone()"
        >
          <Loader2
            v-if="state.permission === 'requesting'"
            class="size-4 animate-spin"
          />
          <Mic
            v-else
            class="size-4"
          />
          {{ t('record.enable') }}
        </button>
        <slot name="after" />
      </div>
      <div
        v-if="state.permission === 'denied'"
        class="flex flex-col items-center gap-1 text-center"
      >
        <ErrorMessage
          class="max-w-xs"
          :error="state.error ?? errorText(t('record.micRefused'))"
        />
        <p class="max-w-xs text-xs text-text-muted">
          {{ t('record.allowHint') }}
        </p>
      </div>
    </template>

    <template v-else>
      <!-- Ready to record: device, processing, and Monitoring choices, then the button itself. -->
      <template v-if="state.phase === 'idle'">
        <div class="flex w-full flex-wrap items-center justify-center gap-2">
          <select
            v-if="state.devices.length > 1"
            class="h-9 max-w-52 truncate rounded-pill bg-card px-4 text-xs font-bold text-text focus:outline-none"
            :aria-label="t('record.microphone')"
            :value="state.selectedDeviceId ?? undefined"
            @change="onSelectDevice"
          >
            <option
              v-for="(device, index) in state.devices"
              :key="device.deviceId"
              :value="device.deviceId"
            >
              {{ deviceLabel(device, index) }}
            </option>
          </select>

          <button
            type="button"
            class="inline-flex h-9 items-center gap-1.5 rounded-pill px-4 text-xs font-bold transition"
            :class="state.processingEnabled ? 'bg-accent text-accent-ink hover:brightness-110' : 'bg-card text-text-muted hover:text-text'"
            :aria-pressed="state.processingEnabled"
            @click="recorder.setProcessing(!state.processingEnabled)"
          >
            <Settings2 class="size-3.5" />
            {{ state.processingEnabled ? t('record.processingOn') : t('record.processingOff') }}
          </button>

          <button
            type="button"
            class="inline-flex h-9 items-center gap-1.5 rounded-pill px-4 text-xs font-bold transition"
            :class="state.monitoring ? 'bg-accent text-accent-ink hover:brightness-110' : 'bg-card text-text-muted hover:text-text'"
            :aria-pressed="state.monitoring"
            @click="state.monitoring = !state.monitoring"
          >
            <Headphones class="size-3.5" />
            {{ state.monitoring ? t('record.monitoringOn') : t('record.monitoringOff') }}
          </button>
        </div>

        <div class="flex items-center justify-center gap-5 sm:gap-8">
          <slot name="before" />
          <button
            type="button"
            class="flex size-20 shrink-0 items-center justify-center rounded-full bg-rec text-white shadow-[0_0_36px_color-mix(in_srgb,var(--color-rec)_55%,transparent)] ring-4 ring-rec/25 transition hover:brightness-110 sm:size-24"
            :aria-label="t('record.record')"
            :title="t('record.record')"
            @click="recorder.startRecording()"
          >
            <span class="size-7 rounded-full bg-white sm:size-8" />
          </button>
          <slot name="after" />
        </div>
      </template>

      <!-- Counting down before the Backing Track and capture both start. -->
      <div
        v-else-if="state.phase === 'counting-down'"
        class="flex flex-col items-center gap-2"
      >
        <p class="flex size-20 items-center justify-center rounded-full border-4 border-rec text-5xl font-black tabular-nums text-text sm:size-24">
          {{ state.countdown }}
        </p>
        <button
          type="button"
          class="inline-flex h-10 items-center rounded-pill px-5 text-xs font-bold text-text-muted transition hover:text-text"
          @click="recorder.cancelCountdown()"
        >
          {{ t('common.cancel') }}
        </button>
      </div>

      <!-- Recording: Stop, ringed by the live level, and a way to throw the Take away. -->
      <div
        v-else-if="state.phase === 'recording'"
        class="flex flex-col items-center gap-2"
      >
        <p class="flex items-center gap-2 text-xs font-extrabold text-rec">
          <span
            class="size-2 animate-pulse rounded-full bg-rec"
            aria-hidden="true"
          />
          {{ t('record.recording') }}
        </p>
        <div
          class="flex size-24 items-center justify-center rounded-full p-1.5 transition-[background] duration-75 sm:size-28"
          :style="ringStyle"
          role="meter"
          :aria-label="t('record.level')"
          :aria-valuenow="Math.round(meterFraction * 100)"
          aria-valuemin="0"
          aria-valuemax="100"
        >
          <button
            type="button"
            class="flex size-full items-center justify-center rounded-full bg-rec text-white shadow-[0_0_36px_color-mix(in_srgb,var(--color-rec)_55%,transparent)] transition hover:brightness-110"
            :aria-label="t('record.stop')"
            :title="t('record.stop')"
            @click="recorder.stopRecording()"
          >
            <Square
              class="size-7"
              fill="currentColor"
            />
          </button>
        </div>
        <!-- Throws the Take away on the spot, rather than saving it only to
             discard it on Review. Small and below Stop, so it is not hit instead. -->
        <button
          type="button"
          class="inline-flex h-10 items-center rounded-pill px-5 text-xs font-bold text-text-muted transition hover:text-text"
          :title="t('record.cancelHint')"
          @click="recorder.cancelRecording()"
        >
          {{ t('record.cancel') }}
        </button>
      </div>

      <!-- Encoding and uploading: nothing to do but wait and show it happening. -->
      <div
        v-else-if="state.phase === 'encoding' || state.phase === 'uploading'"
        class="flex w-full max-w-xs flex-col items-center gap-2"
      >
        <p class="flex items-center gap-2 text-sm font-bold text-text">
          <Loader2 class="size-4 animate-spin" />
          {{ state.phase === 'encoding' ? t('record.preparing') : t('record.saving') }}
        </p>
        <div
          v-if="state.phase === 'uploading'"
          class="h-1.5 w-full overflow-hidden rounded-pill bg-card"
          role="progressbar"
          :aria-valuenow="state.uploadProgress"
          aria-valuemin="0"
          aria-valuemax="100"
        >
          <div
            class="h-full rounded-pill bg-neon transition-[width] duration-300"
            :style="{ width: `${state.uploadProgress}%` }"
          />
        </div>
      </div>

      <!-- Saved: a quiet confirmation, dismissed to record another Take. -->
      <div
        v-else-if="state.phase === 'done'"
        class="flex items-center gap-3 rounded-pill bg-card py-2 pl-4 pr-2"
      >
        <CheckCircle2 class="size-4 shrink-0 text-accent-text" />
        <p class="text-sm font-bold text-text">
          {{ t('record.saved') }}
        </p>
        <button
          type="button"
          class="flex size-8 shrink-0 items-center justify-center rounded-full text-text-muted transition hover:text-text"
          :aria-label="t('record.another')"
          @click="recorder.dismiss()"
        >
          <X class="size-4" />
        </button>
      </div>

      <!-- Failed to upload: the recording is still in memory, so retry costs nothing. -->
      <div
        v-else-if="state.phase === 'error'"
        class="flex flex-col items-center gap-2 text-center"
      >
        <div class="flex items-start gap-2 text-left">
          <AlertCircle class="mt-0.5 size-4 shrink-0 text-negative" />
          <ErrorMessage :error="state.error" />
        </div>
        <div class="flex items-center gap-2">
          <button
            type="button"
            class="inline-flex h-10 items-center gap-1.5 rounded-pill bg-card px-5 text-xs font-bold text-text transition hover:bg-card-alt"
            @click="recorder.retryUpload()"
          >
            <RotateCcw class="size-3.5" />
            {{ t('common.retry') }}
          </button>
          <button
            type="button"
            class="inline-flex h-10 items-center rounded-pill px-4 text-xs font-bold text-text-muted transition hover:text-text"
            @click="recorder.dismiss()"
          >
            {{ t('record.discard') }}
          </button>
        </div>
      </div>
    </template>
  </div>
</template>
