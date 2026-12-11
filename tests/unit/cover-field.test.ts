import { describe, expect, test } from 'vitest'
import { coverFieldFromPixels } from '../../app/utils/cover-field'

/** RGBA pixels: `count` of each colour, in order. */
function pixels(...runs: [rgb: [number, number, number], count: number][]): number[] {
  return runs.flatMap(([[r, g, b], count]) => Array.from({ length: count }, () => [r, g, b, 255]).flat())
}

describe('coverFieldFromPixels', () => {
  test('picks the commonest colour, not the average', () => {
    // A cream ground with a line of black lettering through it.
    const field = coverFieldFromPixels(pixels([[243, 234, 216], 300], [[22, 19, 28], 100]))
    expect(field).toEqual({ color: 'rgb(243 234 216)', pale: true })
  })

  test('keeps white text on a dark field', () => {
    expect(coverFieldFromPixels(pixels([[42, 11, 69], 40]))).toEqual({ color: 'rgb(42 11 69)', pale: false })
  })

  test('averages the colours that fall in the winning bucket', () => {
    const field = coverFieldFromPixels(pixels([[200, 40, 40], 20], [[202, 42, 42], 20]))
    expect(field?.color).toBe('rgb(201 41 41)')
  })

  test('gives nothing for no pixels', () => {
    expect(coverFieldFromPixels([])).toBeNull()
  })
})
