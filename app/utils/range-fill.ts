/**
 * How far along its track a range input's thumb sits, as a CSS percentage.
 * The neon slider (`range-neon` in main.css) paints its gradient fill up to
 * this point, which WebKit has no pseudo-element for. A collapsed or inverted
 * range reads as empty rather than dividing by zero.
 */
export function rangeFillPercent(value: number, min: number, max: number): string {
  if (!Number.isFinite(value) || !Number.isFinite(min) || !Number.isFinite(max) || max <= min) return '0%'
  const fraction = Math.min(1, Math.max(0, (value - min) / (max - min)))
  return `${Math.round(fraction * 10000) / 100}%`
}
