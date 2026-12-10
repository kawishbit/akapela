import { describe, expect, test } from 'vitest'
import { singerHue, singerInitial } from '../../app/utils/singer'

describe('singerHue', () => {
  test('gives the same name the same hue, whatever its case or spacing', () => {
    expect(singerHue('Maya')).toBe(singerHue(' maya '))
  })

  test('stays on the colour wheel', () => {
    for (const name of ['Maya', 'Dimas', 'Jo', 'Priya', '']) {
      const hue = singerHue(name)
      expect(hue).toBeGreaterThanOrEqual(0)
      expect(hue).toBeLessThan(360)
    }
  })

  test('tells different names apart', () => {
    expect(new Set(['Maya', 'Dimas', 'Jo', 'Priya'].map(singerHue)).size).toBe(4)
  })
})

describe('singerInitial', () => {
  test('is the first letter, upper-cased', () => {
    expect(singerInitial('maya')).toBe('M')
    expect(singerInitial('  Élodie')).toBe('É')
  })

  test('keeps a letter outside the Basic Multilingual Plane whole', () => {
    expect(singerInitial('𝓜aya')).toBe('𝓜')
  })

  test('falls back to a question mark for no name at all', () => {
    expect(singerInitial('  ')).toBe('?')
  })
})
