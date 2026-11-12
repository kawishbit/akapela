import { DEFAULT_SEPARATION_MODEL, SEPARATION_MODELS, type SeparationModelName, type SeparationRating } from '~~/server/lib/separators/models'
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

/** What a Separation Model's option tells a singer choosing it, in their Language. */
export interface SeparationModelGuide {
  /** What it is for, in a word or two. The model's own name is shown beside it, untranslated. */
  label: string
  /** When to choose it over the others. */
  pickIf: string
  /** The one to start with: the default a fresh install separates with. */
  recommended: boolean
  speed: SeparationRating
  vocalRemoval: SeparationRating
}

export function separationModelGuide(name: SeparationModelName, t: Translate): SeparationModelGuide {
  return {
    label: t(`separationModels.labels.${name}`),
    pickIf: t(`separationModels.pickIf.${name}`),
    recommended: name === DEFAULT_SEPARATION_MODEL,
    speed: SEPARATION_MODELS[name].speed,
    vocalRemoval: SEPARATION_MODELS[name].vocalRemoval,
  }
}
