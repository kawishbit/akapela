import { describe, expect, test } from 'vitest'
import { otherSeparationModels, separationModelAvailability, separationModelGuide } from '../../app/utils/separation'
import { SEPARATION_MODEL_NAMES } from '../../server/lib/separators/models'
import en from '../../i18n/locales/en.json'
import id from '../../i18n/locales/id.json'
import { englishTranslate } from './i18n'

const t = englishTranslate()

const CATALOG = SEPARATION_MODEL_NAMES.map(name => ({ name }))

describe('otherSeparationModels', () => {
  test('offers every model but the one that made the current Stems', () => {
    expect(otherSeparationModels(CATALOG, 'Inst_HQ_3').map(m => m.name)).toEqual(['Inst_Main', 'Inst_HQ_4', 'Kim_Vocal_2'])
  })

  test('offers every model when there are no Stems', () => {
    expect(otherSeparationModels(CATALOG, null)).toEqual(CATALOG)
  })
})

describe('separationModelAvailability', () => {
  test('says a downloaded model is here', () => {
    expect(separationModelAvailability({ downloaded: true, downloadBytes: 52_786_726 }, t, 'en')).toBe('Downloaded')
  })

  test('says a model not yet here downloads first, and how much', () => {
    expect(separationModelAvailability({ downloaded: false, downloadBytes: 66_759_214 }, t, 'en')).toBe('Not downloaded · 64 MB')
  })
})

describe('separationModelGuide', () => {
  test.each(SEPARATION_MODEL_NAMES)('%s has a label and says when to pick it', (name) => {
    const guide = separationModelGuide(name, t)
    expect(guide.label).not.toContain('separationModels.')
    expect(guide.pickIf).not.toContain('separationModels.')
  })

  test('recommends Inst_Main, and nothing else', () => {
    const recommended = SEPARATION_MODEL_NAMES.filter(name => separationModelGuide(name, t).recommended)
    expect(recommended).toEqual(['Inst_Main'])
  })

  test('rates speed in the order the models measured', () => {
    // Seconds to separate the same 4-minute song on 19 CPU threads (models.ts).
    const measured = { Inst_Main: 66, Inst_HQ_4: 77, Kim_Vocal_2: 90, Inst_HQ_3: 94 }
    const fastestFirst = SEPARATION_MODEL_NAMES.toSorted((a, b) => measured[a] - measured[b])
    const speeds = fastestFirst.map(name => separationModelGuide(name, t).speed)
    expect(speeds).toEqual([3, 2, 1, 1])
  })

  test('rates how much of the voice each removes', () => {
    expect(Object.fromEntries(SEPARATION_MODEL_NAMES.map(name => [name, separationModelGuide(name, t).vocalRemoval])))
      .toEqual({ Inst_Main: 2, Inst_HQ_3: 3, Inst_HQ_4: 3, Kim_Vocal_2: 3 })
  })

  test.each(['en', 'id'] as const)('says it all without jargon in %s', (locale) => {
    const copy = JSON.stringify(locale === 'en' ? en.separationModels : id.separationModels)
    expect(copy).not.toMatch(/kHz|×/)
  })
})
