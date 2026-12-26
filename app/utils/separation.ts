import { DEFAULT_SEPARATION_MODEL, type SeparationModelName } from '~~/server/lib/separators/models'
import { formatMegabytes } from './format'
import type { Translate } from './i18n'

/**
 * What Separate again offers: every Separation Model but the one that made the
 * Stems on disk, since running that one again would make the same Stems.
 */
export function otherSeparationModels<T extends { name: SeparationModelName }>(
  models: readonly T[],
  current: SeparationModelName | null,
): T[] {
  return models.filter(model => model.name !== current)
}

/**
 * What a Separation Model's option says of whether it is here. No model ships
 * with Akapela, so one that isn't here yet says so, and what its first use
 * will download, rather than looking ready.
 */
export function separationModelAvailability(model: { downloaded: boolean, downloadBytes: number }, t: Translate, locale: string): string {
  return model.downloaded
    ? t('separationModels.downloaded')
    : t('separationModels.notDownloaded', { size: formatMegabytes(model.downloadBytes, locale) })
}

/** A one-to-three rating, shown as dots. */
export type ModelScale = 1 | 2 | 3

/**
 * How each Separation Model compares, as Settings and Separate again show it.
 * Speed follows the CPU benchmark recorded in `models.ts`; Vocal removal is
 * how little of the original vocal each leaves in the Instrumental Stem.
 */
const MODEL_SCALES: Record<SeparationModelName, { speed: ModelScale, vocalRemoval: ModelScale }> = {
  Inst_Main: { speed: 3, vocalRemoval: 2 },
  Inst_HQ_3: { speed: 1, vocalRemoval: 3 },
  Inst_HQ_4: { speed: 2, vocalRemoval: 3 },
  Inst_HQ_5: { speed: 2, vocalRemoval: 3 },
  Kim_Inst: { speed: 1, vocalRemoval: 3 },
  Kim_Vocal_2: { speed: 1, vocalRemoval: 3 },
  Voc_FT: { speed: 1, vocalRemoval: 3 },
  // Leaves the backing vocals in on purpose: that is what it is for, and its
  // label says so, but by this scale's own measure it removes the least.
  Karaoke_2: { speed: 3, vocalRemoval: 1 },
}

export interface SeparationModelExplanation {
  /** What a singer calls it, in their Language. */
  label: string
  /** What the model is called everywhere else, UVR forums included; never translated. */
  technicalName: SeparationModelName
  speed: ModelScale
  vocalRemoval: ModelScale
  /** One plain sentence on when to choose it. */
  pickIf: string
  /** The default, which is the one to start with. */
  recommended: boolean
}

/** Everything a Separation Model's option says about it, in the singer's Language. */
export function separationModelExplanation(name: SeparationModelName, t: Translate): SeparationModelExplanation {
  return {
    label: t(`separationModels.labels.${name}`),
    technicalName: name,
    ...MODEL_SCALES[name],
    pickIf: t(`separationModels.pickIf.${name}`),
    recommended: name === DEFAULT_SEPARATION_MODEL,
  }
}
