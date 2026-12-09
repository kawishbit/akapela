import { describe, expect, test } from 'vitest'
import { rangeFillPercent } from '../../app/utils/range-fill'

describe('how far a neon slider is filled', () => {
  test.each([
    [0, 0, 100, '0%'],
    [50, 0, 100, '50%'],
    [100, 0, 100, '100%'],
    [0, -12, 12, '50%'],
    [-12, -12, 12, '0%'],
    [1, 0, 3, '33.33%'],
  ])('%d between %d and %d is %s', (value, min, max, expected) => {
    expect(rangeFillPercent(value, min, max)).toBe(expected)
  })

  test('a value outside the range is clamped to its ends', () => {
    expect(rangeFillPercent(-5, 0, 10)).toBe('0%')
    expect(rangeFillPercent(15, 0, 10)).toBe('100%')
  })

  test('a range with no width, or no number, reads as empty', () => {
    expect(rangeFillPercent(1, 1, 1)).toBe('0%')
    expect(rangeFillPercent(1, 5, 1)).toBe('0%')
    expect(rangeFillPercent(Number.NaN, 0, 10)).toBe('0%')
  })
})
