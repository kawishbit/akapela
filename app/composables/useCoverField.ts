import type { CoverField } from '~/utils/cover-field'

/** What the poster needs from a cover to paint the card below it. */
export interface CoverFieldState extends CoverField {
  /** The cover's bottom row of pixels, as an image to stretch and blur under the fade. */
  edge: string
}

/** The size the cover is drawn at to be sampled: plenty for a colour and a soft edge. */
const SAMPLE_SIZE = 96

/**
 * Samples a cover in the browser for the poster's colour field: the commonest
 * colour along its bottom fifth, and its bottom row as a strip. Null until the
 * cover has loaded, and when there is no cover or it cannot be read.
 */
export function useCoverField(src: MaybeRefOrGetter<string | null>) {
  const field = shallowRef<CoverFieldState | null>(null)

  if (import.meta.client) {
    let current = 0
    watch(() => toValue(src), (url) => {
      const run = ++current
      field.value = null
      if (!url) return
      const img = new Image()
      img.onload = () => {
        if (run !== current) return
        field.value = sample(img)
      }
      img.src = url
    }, { immediate: true })
  }

  return field
}

function sample(img: HTMLImageElement): CoverFieldState | null {
  try {
    const canvas = document.createElement('canvas')
    canvas.width = canvas.height = SAMPLE_SIZE
    const context = canvas.getContext('2d', { willReadFrequently: true })
    if (!context) return null
    // The centre square, as the poster shows it: YouTube thumbnails are wide.
    const side = Math.min(img.naturalWidth, img.naturalHeight)
    context.drawImage(img, (img.naturalWidth - side) / 2, (img.naturalHeight - side) / 2, side, side, 0, 0, SAMPLE_SIZE, SAMPLE_SIZE)
    const fifth = Math.round(SAMPLE_SIZE / 5)
    const colour = coverFieldFromPixels(context.getImageData(0, SAMPLE_SIZE - fifth, SAMPLE_SIZE, fifth).data)
    if (!colour) return null

    const strip = document.createElement('canvas')
    strip.width = SAMPLE_SIZE
    strip.height = 1
    strip.getContext('2d')?.drawImage(canvas, 0, SAMPLE_SIZE - 2, SAMPLE_SIZE, 1, 0, 0, SAMPLE_SIZE, 1)
    return { ...colour, edge: strip.toDataURL('image/png') }
  }
  catch {
    // A cover from another origin taints the canvas; the poster keeps its plain ground.
    return null
  }
}
