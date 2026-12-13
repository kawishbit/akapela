import { describe, expect, test } from 'vitest'
import { otherSeparationModels, separationModelAvailability, separationModelExplanation } from '../../app/utils/separation'
import { DEFAULT_SEPARATION_MODEL, SEPARATION_MODEL_NAMES } from '../../server/lib/separators/models'
import { englishTranslate } from './i18n'

const t = englishTranslate()

const CATALOG = SEPARATION_MODEL_NAMES.map(name => ({ name }))

describe('otherSeparationModels', () => {
  test('offers every model but the one that made the current Stems', () => {
    expect(otherSeparationModels(CATALOG, 'Inst_HQ_3').map(m => m.name))
      .toEqual(['Inst_Main', 'Inst_HQ_4', 'Inst_HQ_5', 'Kim_Inst', 'Kim_Vocal_2', 'Voc_FT', 'Karaoke_2'])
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

describe('separationModelExplanation', () => {
  test('leads with a friendly label and keeps the technical name as it is', () => {
    const explained = separationModelExplanation('Inst_HQ_3', t)
    expect(explained.label).toBe('High quality')
    expect(explained.technicalName).toBe('Inst_HQ_3')
  })

  test('says when to pick it, in plain words', () => {
    expect(separationModelExplanation('Kim_Vocal_2', t).pickIf)
      .toBe('Pick this if you can still hear the singer with the other models.')
  })

  test('recommends the default model, and only that one', () => {
    const recommended = SEPARATION_MODEL_NAMES.filter(name => separationModelExplanation(name, t).recommended)
    expect(recommended).toEqual([DEFAULT_SEPARATION_MODEL])
    expect(separationModelExplanation('Inst_Main', t).label).toBe('Fast')
  })

  test('rates speed in the order the CPU benchmark in models.ts measured', () => {
    // Inst_Main 55-57 s and Karaoke_2 58 s; Inst_HQ_4 and Inst_HQ_5 about 1.3× that;
    // Kim_Vocal_2, Inst_HQ_3, Kim_Inst and Voc_FT about 1.5-1.6×.
    const speed = Object.fromEntries(SEPARATION_MODEL_NAMES.map(name => [name, separationModelExplanation(name, t).speed]))
    expect(speed).toEqual({
      Inst_Main: 3,
      Karaoke_2: 3,
      Inst_HQ_4: 2,
      Inst_HQ_5: 2,
      Inst_HQ_3: 1,
      Kim_Inst: 1,
      Kim_Vocal_2: 1,
      Voc_FT: 1,
    })
  })

  test('rates vocal removal from one to three', () => {
    expect(SEPARATION_MODEL_NAMES.map(name => separationModelExplanation(name, t).vocalRemoval)).toEqual([2, 3, 3, 3, 3, 3, 3, 1])
  })

  test.each(SEPARATION_MODEL_NAMES)('%s has its words in en.json, with no jargon', (name) => {
    const { label, pickIf } = separationModelExplanation(name, t)
    for (const text of [label, pickIf]) {
      expect(text).not.toContain('separationModels.')
      expect(text).not.toMatch(/kHz|×|\d(\.\d+)?x\b/i)
    }
  })
})
