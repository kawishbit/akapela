import { TakeRecorder } from '~/audio/recorder'
import { encodeWav } from '~/audio/wav'
import type { Take } from '~~/server/db/schema'
import type { Adjustments } from '~~/shared/adjustments'
import type { TakeUploadMeta } from '~~/shared/take'
import type { ErrorText } from '~/utils/errors'
import type { Translate } from '~/utils/i18n'

const DEVICE_STORAGE_KEY = 'akapela:mic-device-id'
const COUNTDOWN_SECONDS = 3

export type MicPermission = 'unrequested' | 'requesting' | 'granted' | 'denied'
export type RecordPhase = 'idle' | 'counting-down' | 'recording' | 'encoding' | 'uploading' | 'done' | 'error'

export interface TakeRecorderState {
  permission: MicPermission
  devices: MediaDeviceInfo[]
  selectedDeviceId: string | null
  processingEnabled: boolean
  monitoring: boolean
  armed: boolean
  phase: RecordPhase
  countdown: number
  levelRms: number
  levelPeak: number
  uploadProgress: number
  error: ErrorText | null
  savedTake: Take | null
}

/**
 * Records a Take on the Sing page: microphone permission and device choice,
 * the processing and Monitoring toggles, the countdown, capture through
 * `TakeRecorder`, WAV encoding, and the automatic upload. Recording and
 * Monitoring share the Backing Track's own AudioContext (`player.getAudioContext`)
 * so the vocal and the backing advance on one audio clock (ADR 0006).
 */
export function useTakeRecorder(trackId: Ref<string>) {
  const { t } = useI18n()
  const player = usePlayer()
  const { micProcessingDefault, monitoringDefault } = useSettings()

  const state = ref<TakeRecorderState>({
    permission: 'unrequested',
    devices: [],
    selectedDeviceId: null,
    processingEnabled: micProcessingDefault.value,
    monitoring: monitoringDefault.value,
    armed: false,
    phase: 'idle',
    countdown: 0,
    levelRms: 0,
    levelPeak: 0,
    uploadProgress: 0,
    error: null,
    savedTake: null,
  })

  // Settings load asynchronously and may still be in flight when this state is
  // created; keep tracking the singer's saved defaults until the microphone is
  // actually requested, past which a toggle is the singer's for the session.
  watch([micProcessingDefault, monitoringDefault], ([processing, monitoring]) => {
    if (state.value.permission !== 'unrequested') return
    state.value.processingEnabled = processing
    state.value.monitoring = monitoring
  })

  let stream: MediaStream | undefined
  let recorder: TakeRecorder | undefined
  let monitorSource: MediaStreamAudioSourceNode | undefined
  let monitorGain: GainNode | undefined
  let countdownTimer: ReturnType<typeof setInterval> | undefined
  let startPositionMs = 0
  let recordedAdjustments: Adjustments = { ...player.state.value.adjustments }
  let recordedBackingSource = player.state.value.backingSource
  // Stem Levels stay live while recording (fading the Guide Vocal out
  // mid-song is a real use), but the Take keeps where they started, as it does
  // the Adjustments.
  let recordedStemLevels = { ...player.state.value.stemLevels }
  let pendingUpload: { wavBytes: Uint8Array, durationMs: number } | undefined

  watch(() => state.value.monitoring, (on) => {
    if (monitorGain) monitorGain.gain.value = on ? 1 : 0
  })

  /** Grants microphone access with today's constraints and lists input devices. Call once. */
  async function enableMicrophone(): Promise<void> {
    if (state.value.permission === 'requesting') return
    state.value.permission = 'requesting'
    state.value.error = null
    try {
      await openStream(loadRememberedDeviceId())
      state.value.permission = 'granted'
      await refreshDevices()
    }
    catch (e) {
      state.value.permission = 'denied'
      state.value.error = microphoneFailure(e, t)
    }
  }

  async function refreshDevices(): Promise<void> {
    const all = await navigator.mediaDevices.enumerateDevices()
    state.value.devices = all.filter(d => d.kind === 'audioinput')
  }

  /** Switches the input device, remembered for next time on this browser. */
  async function selectDevice(deviceId: string): Promise<void> {
    if (deviceId === state.value.selectedDeviceId || state.value.phase !== 'idle') return
    try {
      await openStream(deviceId)
      saveRememberedDeviceId(deviceId)
    }
    catch (e) {
      state.value.error = microphoneFailure(e, t)
    }
  }

  /** Turns echo cancellation, noise suppression, and auto gain on or off together. */
  async function setProcessing(enabled: boolean): Promise<void> {
    if (enabled === state.value.processingEnabled || state.value.phase !== 'idle') return
    state.value.processingEnabled = enabled
    if (stream) {
      try {
        await openStream(state.value.selectedDeviceId)
      }
      catch (e) {
        state.value.error = microphoneFailure(e, t)
      }
    }
  }

  async function openStream(deviceId?: string | null): Promise<void> {
    const audio: MediaTrackConstraints = {
      echoCancellation: state.value.processingEnabled,
      noiseSuppression: state.value.processingEnabled,
      autoGainControl: state.value.processingEnabled,
    }
    if (deviceId) audio.deviceId = { exact: deviceId }
    const next = await navigator.mediaDevices.getUserMedia({ audio })
    closeStream()
    stream = next
    state.value.selectedDeviceId = next.getAudioTracks()[0]?.getSettings().deviceId ?? deviceId ?? null
    state.value.armed = true
  }

  function closeStream(): void {
    stream?.getTracks().forEach(track => track.stop())
    stream = undefined
    state.value.armed = false
  }

  /** Runs the countdown, starts the Backing Track, and begins capture from the current song position. */
  async function startRecording(): Promise<void> {
    if (state.value.phase !== 'idle' || !stream) return
    const context = player.getAudioContext()
    if (!context) {
      state.value.error = errorText(t('record.notLoaded'))
      return
    }
    state.value.error = null
    // The engine reports position as a sample-rate-derived float (exactly whole
    // only when the frame happens to divide evenly into milliseconds, which is
    // essentially never once playback has moved); the API needs a whole
    // millisecond the way `durationMs` below already is.
    startPositionMs = Math.round(player.state.value.positionMs)
    recordedAdjustments = { ...player.state.value.adjustments }
    recordedBackingSource = player.state.value.backingSource
    recordedStemLevels = { ...player.state.value.stemLevels }
    if (player.state.value.playing) player.pause()
    // A resume triggered from this click satisfies the browser's user-gesture
    // requirement; the countdown that follows runs on a timer, not a gesture.
    if (context.state !== 'running') await context.resume()

    state.value.phase = 'counting-down'
    state.value.countdown = COUNTDOWN_SECONDS
    const finishedCountdown = await new Promise<boolean>((resolve) => {
      countdownTimer = setInterval(() => {
        state.value.countdown -= 1
        if (state.value.countdown > 0) return
        clearInterval(countdownTimer)
        countdownTimer = undefined
        resolve(state.value.phase === 'counting-down')
      }, 1000)
    })
    if (!finishedCountdown || !stream) return

    // A cancelled recorder can still report as it winds down; only the
    // current one speaks for the meter and errors.
    const current: TakeRecorder = new TakeRecorder({
      onLevel: (rms, peak) => {
        if (recorder !== current) return
        state.value.levelRms = rms
        state.value.levelPeak = peak
      },
      onError: (message) => {
        if (recorder !== current) return
        state.value.error = { message: t('record.captureStopped'), details: message }
      },
    })
    recorder = current
    monitorSource = context.createMediaStreamSource(stream)
    monitorGain = context.createGain()
    monitorGain.gain.value = state.value.monitoring ? 1 : 0
    monitorSource.connect(monitorGain).connect(context.destination)

    await current.start(context, stream)
    void player.play()
    state.value.phase = 'recording'
  }

  /** Cancels a countdown in progress without recording anything. */
  function cancelCountdown(): void {
    if (state.value.phase !== 'counting-down') return
    if (countdownTimer) clearInterval(countdownTimer)
    countdownTimer = undefined
    state.value.phase = 'idle'
  }

  /**
   * Stops capture and throws away what was recorded, without uploading it,
   * then puts the Backing Track back where the Take started, so pressing
   * Record again retries the same part of the song.
   */
  function cancelRecording(): void {
    if (state.value.phase !== 'recording' || !recorder) return
    player.pause()
    const cancelled = recorder
    recorder = undefined
    // Stopping is still what releases the capture worklet; its audio is discarded.
    void cancelled.stop()
    disconnectMonitor()
    state.value.levelRms = 0
    state.value.levelPeak = 0
    state.value.error = null
    state.value.phase = 'idle'
    player.seek(startPositionMs)
  }

  /** Stops capture, encodes what was recorded to WAV, and uploads it. */
  async function stopRecording(): Promise<void> {
    if (state.value.phase !== 'recording' || !recorder) return
    player.pause()
    state.value.phase = 'encoding'
    const audio = await recorder.stop()
    recorder = undefined
    disconnectMonitor()
    state.value.levelRms = 0
    state.value.levelPeak = 0

    const durationMs = Math.round((audio.channels[0]!.length / audio.sampleRate) * 1000)
    const wavBytes = encodeWav(audio)
    await upload(wavBytes, durationMs)
  }

  async function upload(wavBytes: Uint8Array, durationMs: number): Promise<void> {
    state.value.phase = 'uploading'
    state.value.uploadProgress = 0
    pendingUpload = { wavBytes, durationMs }
    try {
      const take = await uploadTake(
        trackId.value,
        wavBytes,
        {
          startPositionMs,
          durationMs,
          adjustments: recordedAdjustments,
          backingSource: recordedBackingSource,
          stemLevels: recordedStemLevels,
        },
        (percent) => { state.value.uploadProgress = percent },
      )
      pendingUpload = undefined
      state.value.savedTake = take
      state.value.phase = 'done'
    }
    catch (e) {
      state.value.error = describeError(e, t, { headline: t('record.uploadFailed') })
      state.value.phase = 'error'
    }
  }

  /** Retries the upload of the last recorded Take after a failure, without re-recording. */
  function retryUpload(): void {
    if (pendingUpload) void upload(pendingUpload.wavBytes, pendingUpload.durationMs)
  }

  /** Clears a confirmation or error, ready to record again. */
  function dismiss(): void {
    state.value.phase = 'idle'
    state.value.savedTake = null
    state.value.error = null
    pendingUpload = undefined
  }

  function disconnectMonitor(): void {
    monitorSource?.disconnect()
    monitorGain?.disconnect()
    monitorSource = undefined
    monitorGain = undefined
  }

  /** Releases the microphone and any live audio nodes; call when leaving the Sing page. */
  function destroy(): void {
    if (countdownTimer) clearInterval(countdownTimer)
    countdownTimer = undefined
    disconnectMonitor()
    closeStream()
  }

  return {
    state,
    enableMicrophone,
    selectDevice,
    setProcessing,
    startRecording,
    cancelCountdown,
    cancelRecording,
    stopRecording,
    retryUpload,
    dismiss,
    destroy,
  }
}

function loadRememberedDeviceId(): string | null {
  try {
    return localStorage.getItem(DEVICE_STORAGE_KEY)
  }
  catch {
    return null
  }
}

function saveRememberedDeviceId(deviceId: string): void {
  try {
    localStorage.setItem(DEVICE_STORAGE_KEY, deviceId)
  }
  catch {
    // Private browsing or storage disabled; the choice just won't stick.
  }
}

/**
 * Why the microphone could not be opened, in the words that say what to do:
 * the browser refused it, or there is none. Anything else is unexpected, with
 * the browser's own reason as the Details.
 */
function microphoneFailure(error: unknown, t: Translate): ErrorText {
  const name = error instanceof DOMException ? error.name : ''
  if (name === 'NotAllowedError' || name === 'SecurityError') return errorText(t('record.micRefused'))
  if (name === 'NotFoundError' || name === 'OverconstrainedError') return errorText(t('record.noMic'))
  return describeError(error, t, { headline: t('record.micFailed') })
}

/**
 * Uploads a Take with `XMLHttpRequest`, the only way to observe upload
 * progress in the browser. A refusal rejects with the server's body as `data`,
 * the shape `describeError` reads a `$fetch` failure in, so its code comes
 * through.
 */
function uploadTake(
  trackId: string,
  wavBytes: Uint8Array,
  meta: TakeUploadMeta,
  onProgress: (percent: number) => void,
): Promise<Take> {
  return new Promise((resolve, reject) => {
    const form = new FormData()
    // @types/node's Uint8Array<ArrayBufferLike> augmentation doesn't satisfy DOM's BlobPart in this TS config.
    form.append('file', new Blob([wavBytes as unknown as BlobPart], { type: 'audio/wav' }), 'take.wav')
    form.append('meta', JSON.stringify(meta))

    const xhr = new XMLHttpRequest()
    xhr.open('POST', `/api/tracks/${trackId}/takes`)
    xhr.upload.onprogress = (event) => {
      if (event.lengthComputable) onProgress(Math.round((event.loaded / event.total) * 100))
    }
    xhr.onload = () => {
      if (xhr.status >= 200 && xhr.status < 300) resolve(JSON.parse(xhr.responseText) as Take)
      else reject(Object.assign(new Error(`HTTP ${xhr.status}`), { data: responseBody(xhr) }))
    }
    xhr.onerror = () => reject(new Error('network error'))
    xhr.send(form)
  })
}

function responseBody(xhr: XMLHttpRequest): unknown {
  try {
    return JSON.parse(xhr.responseText)
  }
  catch {
    return undefined
  }
}
