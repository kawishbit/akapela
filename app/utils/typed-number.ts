/**
 * A number the singer typed into a readout, or null when there is none.
 * Units and spaces are ignored ("120%", "-3 st"), a comma counts as the
 * decimal point the way Indonesian writes it, and "5k" means 5000 for Hz.
 */
export function parseTypedNumber(text: string): number | null {
  const cleaned = text.trim().toLowerCase().replace(',', '.')
  const match = /^([+-]?\d*\.?\d+)\s*(k?)/.exec(cleaned.replace(/[^\d.+\-k]/g, ''))
  if (!match) return null
  const value = Number(match[1]) * (match[2] ? 1000 : 1)
  return Number.isFinite(value) ? value : null
}

/** A typed number held inside a readout's range. */
export function clampTyped(value: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, value))
}
