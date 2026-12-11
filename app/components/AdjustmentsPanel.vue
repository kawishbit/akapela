<script setup lang="ts">
import { Link2, Link2Off, Loader2, Minus, Plus, RotateCcw, X } from 'lucide-vue-next'
import {
  DEFAULT_ADJUSTMENTS,
  LOWPASS_HZ_MAX,
  LOWPASS_HZ_MIN,
  PITCH_SEMITONES_MAX,
  PITCH_SEMITONES_MIN,
  REVERB_AMOUNT_MAX,
  REVERB_AMOUNT_MIN,
  TEMPO_PERCENT_MAX,
  TEMPO_PERCENT_MIN,
  effectivePitchSemitones,
  type Adjustments,
} from '~~/shared/adjustments'
import { presetAdjustments } from '~~/shared/preset'

/**
 * The Mixing desk: Pitch and Tempo as big readouts with fine steps, and the
 * effects as vertical faders. The Track page puts its Stem Levels in the
 * `faders` slot, so everything that changes the sound sits on one desk.
 */
const props = defineProps<{ adjustments: Adjustments }>()
defineSlots<{ faders?: () => unknown }>()
const emit = defineEmits<{ change: [patch: Partial<Adjustments>], reset: [] }>()

const { t, locale } = useI18n()
const presets = usePresets()

/** A tap applies all five fields at once, through the same path Reset already uses. */
function applyPreset(id: string) {
  const preset = presets.list.value.find(p => p.id === id)
  if (preset) emit('change', presetAdjustments(preset))
}

const savingAs = ref(false)
const saveName = ref('')

function startSaveAs() {
  saveName.value = ''
  savingAs.value = true
}

function cancelSaveAs() {
  savingAs.value = false
}

async function confirmSaveAs() {
  const name = saveName.value.trim()
  if (!name) return
  if (await presets.save(name, props.adjustments)) savingAs.value = false
}

async function deletePreset(id: string) {
  await presets.remove(id)
}

const isDefault = computed(() =>
  props.adjustments.pitchSemitones === DEFAULT_ADJUSTMENTS.pitchSemitones
  && props.adjustments.tempoPercent === DEFAULT_ADJUSTMENTS.tempoPercent
  && props.adjustments.linked === DEFAULT_ADJUSTMENTS.linked
  && props.adjustments.reverbAmount === DEFAULT_ADJUSTMENTS.reverbAmount
  && props.adjustments.lowpassHz === DEFAULT_ADJUSTMENTS.lowpassHz,
)

/** The pitch actually heard: the setting, or whatever the tempo implies when linked. */
const heardPitch = computed(() => effectivePitchSemitones(props.adjustments))

function setPitch(semitones: number) {
  const clamped = Math.max(PITCH_SEMITONES_MIN, Math.min(PITCH_SEMITONES_MAX, Math.round(semitones)))
  if (clamped !== props.adjustments.pitchSemitones) emit('change', { pitchSemitones: clamped })
}

function setTempo(percent: number) {
  const clamped = Math.max(TEMPO_PERCENT_MIN, Math.min(TEMPO_PERCENT_MAX, Math.round(percent)))
  if (clamped !== props.adjustments.tempoPercent) emit('change', { tempoPercent: clamped })
}

function onPitchInput(event: Event) {
  setPitch(Number((event.target as HTMLInputElement).value))
}

function onTempoInput(event: Event) {
  setTempo(Number((event.target as HTMLInputElement).value))
}

function setReverb(amount: number) {
  const clamped = Math.max(REVERB_AMOUNT_MIN, Math.min(REVERB_AMOUNT_MAX, Math.round(amount)))
  if (clamped !== props.adjustments.reverbAmount) emit('change', { reverbAmount: clamped })
}

function onReverbInput(event: Event) {
  setReverb(Number((event.target as HTMLInputElement).value))
}

/** Slider steps, mapped log-scaled onto the Hz range so the low end (where the ear is sensitive) gets more of the travel. */
const LOWPASS_SLIDER_MAX = 1000
const lowpassLogMin = Math.log(LOWPASS_HZ_MIN)
const lowpassLogMax = Math.log(LOWPASS_HZ_MAX)

const lowpassSliderValue = computed(() => {
  const fraction = (Math.log(props.adjustments.lowpassHz) - lowpassLogMin) / (lowpassLogMax - lowpassLogMin)
  return Math.round(fraction * LOWPASS_SLIDER_MAX)
})

function setLowpass(hz: number) {
  const clamped = Math.max(LOWPASS_HZ_MIN, Math.min(LOWPASS_HZ_MAX, Math.round(hz)))
  if (clamped !== props.adjustments.lowpassHz) emit('change', { lowpassHz: clamped })
}

function onLowpassInput(event: Event) {
  const sliderValue = Number((event.target as HTMLInputElement).value)
  const fraction = sliderValue / LOWPASS_SLIDER_MAX
  setLowpass(Math.exp(lowpassLogMin + fraction * (lowpassLogMax - lowpassLogMin)))
}
</script>

<template>
  <section
    class="rounded-[18px] bg-surface p-5"
    :aria-label="t('adjustments.heading')"
  >
    <div class="flex flex-wrap items-center justify-between gap-3">
      <h2 class="text-[17px] font-extrabold tracking-tight">
        {{ t('adjustments.heading') }}
      </h2>
      <div
        class="flex flex-wrap items-center gap-1.5"
        role="group"
        :aria-label="t('adjustments.presets')"
      >
        <div
          v-for="preset in presets.list.value"
          :key="preset.id"
          class="group/pill relative"
        >
          <button
            type="button"
            class="inline-flex h-9 items-center rounded-pill bg-card px-3.5 text-xs font-bold text-text transition hover:bg-card-alt"
            @click="applyPreset(preset.id)"
          >
            {{ preset.name }}
          </button>
          <!-- A saved preset's delete sits on its corner as a badge, so every
               chip keeps the same padding. It shows on hover or focus, and
               always where there is no hover to reveal it. The badge is small;
               its tap target reaches past it. -->
          <button
            v-if="!preset.builtIn"
            type="button"
            class="absolute -right-1.5 -top-1.5 flex size-5 items-center justify-center rounded-full bg-card-alt text-text-muted opacity-0 shadow-[0_0_0_2px_var(--color-surface)] transition before:absolute before:-inset-2 before:content-[''] hover:bg-negative hover:text-white focus-visible:opacity-100 group-hover/pill:opacity-100 group-focus-within/pill:opacity-100 [@media(hover:none)]:opacity-100"
            :aria-label="t('adjustments.deletePreset', { name: preset.name })"
            :title="t('adjustments.deletePreset', { name: preset.name })"
            @click="deletePreset(preset.id)"
          >
            <X class="size-3" />
          </button>
        </div>
        <button
          type="button"
          class="inline-flex h-9 items-center gap-1.5 rounded-pill px-3.5 text-xs font-bold transition"
          :class="adjustments.linked ? 'bg-accent text-accent-ink shadow-glow hover:brightness-110' : 'bg-card text-text hover:bg-card-alt'"
          :aria-pressed="adjustments.linked"
          @click="emit('change', { linked: !adjustments.linked })"
        >
          <Link2
            v-if="adjustments.linked"
            class="size-3.5"
          />
          <Link2Off
            v-else
            class="size-3.5"
          />
          {{ t('adjustments.link') }}
        </button>
        <form
          v-if="savingAs"
          class="flex items-center gap-1.5"
          @submit.prevent="confirmSaveAs"
        >
          <input
            v-model="saveName"
            type="text"
            autofocus
            :placeholder="t('adjustments.presetName')"
            maxlength="60"
            class="h-9 w-36 rounded-pill border border-border-light bg-ground px-3 text-xs font-bold text-text outline-none focus:border-text"
            @keydown.escape="cancelSaveAs"
          >
          <button
            type="submit"
            class="flex h-9 items-center rounded-pill bg-accent px-3 text-xs font-bold text-accent-ink shadow-glow transition hover:brightness-110 disabled:opacity-60"
            :disabled="presets.saving.value || saveName.trim().length === 0"
          >
            <Loader2
              v-if="presets.saving.value"
              class="size-3.5 animate-spin"
            />
            <span v-else>{{ t('common.save') }}</span>
          </button>
          <button
            type="button"
            class="flex size-9 items-center justify-center rounded-full text-text-muted transition hover:bg-surface-mid hover:text-text"
            :aria-label="t('adjustments.cancelSave')"
            @click="cancelSaveAs"
          >
            <X class="size-4" />
          </button>
        </form>
        <button
          v-else
          type="button"
          class="inline-flex h-9 items-center gap-1.5 rounded-pill border border-dashed border-border-light px-3.5 text-xs font-bold text-text-muted transition hover:border-text hover:text-text"
          @click="startSaveAs"
        >
          <Plus class="size-3.5" />
          {{ t('adjustments.saveAs') }}
        </button>
        <button
          type="button"
          class="inline-flex h-9 items-center gap-1.5 rounded-pill px-3 text-xs font-bold text-text-muted transition hover:text-text disabled:opacity-40 disabled:hover:text-text-muted"
          :disabled="isDefault"
          @click="emit('reset')"
        >
          <RotateCcw class="size-3.5" />
          {{ t('adjustments.reset') }}
        </button>
      </div>
    </div>

    <ErrorMessage
      class="mt-3"
      :error="presets.saveError.value"
    />

    <!-- One row, like a desk: the two big readouts, a rule, then the faders. -->
    <div class="mt-4 grid items-stretch gap-[18px] xl:grid-cols-[minmax(0,1fr)_1px_auto]">
      <div class="flex flex-col gap-3">
        <div class="grid h-full gap-[18px] sm:grid-cols-2">
          <!-- Pitch -->
          <div class="flex flex-col items-center justify-between gap-2 rounded-[14px] bg-card p-3.5">
            <label
              for="adjust-pitch"
              class="text-sm font-bold text-text-muted"
            >{{ t('adjustments.pitch') }}</label>
            <EditableValue
              class="text-5xl font-black tracking-tight"
              :class="adjustments.linked ? 'text-text-muted' : 'text-text'"
              :text="formatPitch(heardPitch, locale)"
              :value="adjustments.pitchSemitones"
              :min="PITCH_SEMITONES_MIN"
              :max="PITCH_SEMITONES_MAX"
              unit="st"
              :name="t('adjustments.pitch')"
              :disabled="adjustments.linked"
              @commit="setPitch"
            />
            <div class="flex w-full items-center gap-2">
              <button
                type="button"
                class="flex size-10 shrink-0 items-center justify-center rounded-full bg-surface text-text transition hover:bg-ground disabled:text-text-muted disabled:hover:bg-surface"
                :disabled="adjustments.linked || adjustments.pitchSemitones <= PITCH_SEMITONES_MIN"
                :aria-label="t('adjustments.lowerPitch')"
                @click="setPitch(adjustments.pitchSemitones - 1)"
              >
                <Minus class="size-4" />
              </button>
              <input
                id="adjust-pitch"
                v-range-fill
                type="range"
                class="h-10 min-w-0 flex-1 cursor-pointer range-neon disabled:cursor-default disabled:opacity-50"
                :min="PITCH_SEMITONES_MIN"
                :max="PITCH_SEMITONES_MAX"
                step="1"
                :value="Math.round(heardPitch)"
                :disabled="adjustments.linked"
                :aria-label="t('adjustments.pitchSlider')"
                :aria-valuetext="formatPitch(heardPitch, locale)"
                @input="onPitchInput"
              >
              <button
                type="button"
                class="flex size-10 shrink-0 items-center justify-center rounded-full bg-surface text-text transition hover:bg-ground disabled:text-text-muted disabled:hover:bg-surface"
                :disabled="adjustments.linked || adjustments.pitchSemitones >= PITCH_SEMITONES_MAX"
                :aria-label="t('adjustments.raisePitch')"
                @click="setPitch(adjustments.pitchSemitones + 1)"
              >
                <Plus class="size-4" />
              </button>
            </div>
            <p
              v-if="adjustments.linked"
              class="-mt-1 text-xs text-text-muted"
            >
              {{ t('adjustments.followingTempo') }}
            </p>
          </div>

          <!-- Tempo -->
          <div class="flex flex-col items-center justify-between gap-2 rounded-[14px] bg-card p-3.5">
            <label
              for="adjust-tempo"
              class="text-sm font-bold text-text-muted"
            >{{ t('adjustments.tempo') }}</label>
            <EditableValue
              class="text-5xl font-black tracking-tight"
              :text="formatTempo(adjustments.tempoPercent)"
              :value="adjustments.tempoPercent"
              :min="TEMPO_PERCENT_MIN"
              :max="TEMPO_PERCENT_MAX"
              unit="%"
              :name="t('adjustments.tempo')"
              @commit="setTempo"
            />
            <div class="flex w-full items-center gap-2">
              <button
                type="button"
                class="flex size-10 shrink-0 items-center justify-center rounded-full bg-surface text-text transition hover:bg-ground disabled:text-text-muted disabled:hover:bg-surface"
                :disabled="adjustments.tempoPercent <= TEMPO_PERCENT_MIN"
                :aria-label="t('adjustments.slower')"
                @click="setTempo(adjustments.tempoPercent - 1)"
              >
                <Minus class="size-4" />
              </button>
              <input
                id="adjust-tempo"
                v-range-fill
                type="range"
                class="h-10 min-w-0 flex-1 cursor-pointer range-neon"
                :min="TEMPO_PERCENT_MIN"
                :max="TEMPO_PERCENT_MAX"
                step="1"
                :value="adjustments.tempoPercent"
                :aria-label="t('adjustments.tempoSlider')"
                :aria-valuetext="formatTempo(adjustments.tempoPercent)"
                @input="onTempoInput"
              >
              <button
                type="button"
                class="flex size-10 shrink-0 items-center justify-center rounded-full bg-surface text-text transition hover:bg-ground disabled:text-text-muted disabled:hover:bg-surface"
                :disabled="adjustments.tempoPercent >= TEMPO_PERCENT_MAX"
                :aria-label="t('adjustments.faster')"
                @click="setTempo(adjustments.tempoPercent + 1)"
              >
                <Plus class="size-4" />
              </button>
            </div>
          </div>
        </div>

      </div>

      <span
        class="hidden bg-border xl:block"
        aria-hidden="true"
      />
      <!-- The faders: the Track's Stem Levels when it has Stems, then the effects. -->
      <div class="flex items-stretch justify-center gap-2 overflow-x-auto rounded-[14px] bg-card p-3 xl:justify-start xl:rounded-none xl:bg-transparent xl:p-0">
        <slot name="faders" />
        <div
          v-if="$slots.faders"
          class="mx-1 w-px shrink-0 bg-border"
          aria-hidden="true"
        />
        <div class="flex w-[4.5rem] flex-col items-center gap-2 text-center">
          <input
            id="adjust-reverb"
            v-range-fill
            type="range"
            class="h-36 cursor-pointer range-fader"
            :min="REVERB_AMOUNT_MIN"
            :max="REVERB_AMOUNT_MAX"
            step="1"
            :value="adjustments.reverbAmount"
            :aria-label="t('adjustments.reverbSlider')"
            :aria-valuetext="formatReverbAmount(adjustments.reverbAmount)"
            @input="onReverbInput"
          >
          <EditableValue
            class="text-sm font-extrabold"
            :text="formatReverbAmount(adjustments.reverbAmount)"
            :value="adjustments.reverbAmount"
            :min="REVERB_AMOUNT_MIN"
            :max="REVERB_AMOUNT_MAX"
            unit="%"
            :name="t('adjustments.reverb')"
            @commit="setReverb"
          />
          <label
            for="adjust-reverb"
            class="text-xs font-bold leading-tight text-text-soft"
          >{{ t('adjustments.reverb') }}</label>
        </div>
        <div class="flex w-[4.5rem] flex-col items-center gap-2 text-center">
          <input
            id="adjust-lowpass"
            v-range-fill
            type="range"
            class="h-36 cursor-pointer range-fader"
            min="0"
            :max="LOWPASS_SLIDER_MAX"
            step="1"
            :value="lowpassSliderValue"
            :aria-label="t('adjustments.lowpassSlider')"
            :aria-valuetext="formatLowpassHz(adjustments.lowpassHz, t('adjustments.lowpassOff'), locale)"
            @input="onLowpassInput"
          >
          <EditableValue
            class="whitespace-nowrap text-sm font-extrabold"
            :text="formatLowpassHz(adjustments.lowpassHz, t('adjustments.lowpassOff'), locale)"
            :value="adjustments.lowpassHz"
            :min="LOWPASS_HZ_MIN"
            :max="LOWPASS_HZ_MAX"
            unit="Hz"
            :name="t('adjustments.lowpass')"
            @commit="setLowpass"
          />
          <label
            for="adjust-lowpass"
            class="text-xs font-bold leading-tight text-text-soft"
          >{{ t('adjustments.lowpass') }}</label>
        </div>
      </div>
    </div>
  </section>
</template>
