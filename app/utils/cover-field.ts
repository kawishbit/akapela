/**
 * The colour field under a Track's cover on the poster: the cover's commonest
 * colour along its bottom fifth, and whether text on it should be dark.
 */
export interface CoverField {
  /** The field colour, as `rgb(r g b)`. */
  color: string
  /** True when the field is pale enough that text on it should be dark. */
  pale: boolean
}

/** Above this relative luminance (0–1), text on the field turns dark. */
const PALE_LUMINANCE = 0.55

/**
 * Picks the field colour from RGBA pixels, such as the bottom fifth of the cover.
 * Colours are grouped into coarse buckets and the fullest bucket wins, so a line
 * of black lettering does not muddy a cream cover into grey. Every fourth pixel
 * is enough. Returns null when there are no pixels.
 */
export function coverFieldFromPixels(pixels: ArrayLike<number>): CoverField | null {
  const buckets = new Map<number, { n: number, r: number, g: number, b: number }>()
  for (let i = 0; i + 2 < pixels.length; i += 16) {
    const r = pixels[i]!
    const g = pixels[i + 1]!
    const b = pixels[i + 2]!
    const key = ((r >> 4) << 8) | ((g >> 4) << 4) | (b >> 4)
    const bucket = buckets.get(key) ?? { n: 0, r: 0, g: 0, b: 0 }
    bucket.n++
    bucket.r += r
    bucket.g += g
    bucket.b += b
    buckets.set(key, bucket)
  }
  let top: { n: number, r: number, g: number, b: number } | undefined
  for (const bucket of buckets.values()) {
    if (!top || bucket.n > top.n) top = bucket
  }
  if (!top) return null
  const r = Math.round(top.r / top.n)
  const g = Math.round(top.g / top.n)
  const b = Math.round(top.b / top.n)
  return {
    color: `rgb(${r} ${g} ${b})`,
    pale: (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255 > PALE_LUMINANCE,
  }
}
