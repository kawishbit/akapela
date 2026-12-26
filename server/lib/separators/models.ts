/**
 * The Separation Models a singer can choose from (ADR 0008 amendment): only
 * MDX-Net, since every other family needs a pipeline of its own.
 *
 * No value below is guessed. Each entry was checked the way
 * ADR 0008 asks, against the file that downloads from its
 * URL (2026-09-28):
 *
 * - `partialMd5` is the MD5 of the file's last 10,000 KiB — the key
 *   `audio-separator` and UVR look a model up by (`calculate-model-hashes.py`'s
 *   scheme) — and the download is refused unless it matches.
 * - `nFft`, `compensate`, and `primaryStem` are that key's entry in UVR's
 *   `mdx_model_data/model_data_new.json` registry (`mdx_n_fft_scale_set`,
 *   `compensate`, `primary_stem`).
 * - `downloadBytes` is that file's size.
 * - `dimF` and `segmentSize` are the model's own ONNX input shape, read off
 *   the graph (`[batch, 4, dimF, segmentSize]`), which agrees with the
 *   registry's `mdx_dim_f_set` in every case.
 * - `hopLength` and `overlap` are `Separator`'s library-wide MDX defaults
 *   (`separator.py`'s `mdx_params`), not per-model entries in that registry.
 *
 * A model's frequency cutoff is `dimF × 44100 / nFft` (17.6 kHz for
 * `Inst_Main` and `Kim_Vocal_2`, the full range for the other two): the model
 * never sees the spectrum above it, so what is up there lands in the
 * secondary Stem's subtraction instead of being separated.
 *
 * Speed, measured 2026-12-10 on one machine (Intel Core Ultra 7 255HX, 20
 * logical cores): the same 4-minute 44.1 kHz stereo song through
 * `separate-cli.ts`, CPU only, at the default core limit (19 threads), wall
 * time including model load and WAV writes:
 *
 * - `Inst_Main`: 57 s
 * - `Inst_HQ_4`: 67 s (1.2× `Inst_Main`)
 * - `Kim_Vocal_2`: 85 s (1.5×)
 * - `Inst_HQ_3`: 86 s (1.5×)
 *
 * The four added on 2026-12-13, measured on the same machine the same way, on
 * a 3 min 43 s song, beside `Inst_Main` and `Inst_HQ_4` again for scale:
 *
 * - `Inst_Main`: 55 s
 * - `Karaoke_2`: 58 s (1.05×)
 * - `Inst_HQ_5`: 73 s (1.3×), `Inst_HQ_4` 75 s on this song
 * - `Kim_Inst`, `Voc_FT`: 87 s (1.6×)
 *
 * The Speed scale Settings shows (`app/utils/separation.ts`) follows this order.
 *
 * Imports nothing, so `separate-cli.ts` can load it under plain Node, and the
 * compose image, which copies only this directory, carries it.
 */

/**
 * In the order Settings lists them: the Instrumental models, then the vocal
 * models, then Karaoke, which keeps the backing vocals in the Instrumental.
 */
export const SEPARATION_MODEL_NAMES = [
  'Inst_Main',
  'Inst_HQ_3',
  'Inst_HQ_4',
  'Inst_HQ_5',
  'Kim_Inst',
  'Kim_Vocal_2',
  'Voc_FT',
  'Karaoke_2',
] as const
export type SeparationModelName = (typeof SEPARATION_MODEL_NAMES)[number]

/** What a Separation is asked for with when nobody chose otherwise, and what made every Stem before there was a choice. */
export const DEFAULT_SEPARATION_MODEL: SeparationModelName = 'Inst_Main'

/** Which Stem the model's own output is. The other is the mix minus it (`mdx-net.ts`). */
export type PrimaryStem = 'instrumental' | 'vocals'

export interface MdxNetConfig {
  nFft: number
  hopLength: number
  dimF: number
  segmentSize: number
  overlap: number
  /** Only used computing the secondary Stem — a scalar correction on the primary, subtracted from the mix. */
  compensate: number
  primaryStem: PrimaryStem
}

export interface SeparationModel {
  name: SeparationModelName
  fileName: string
  partialMd5: string
  /** The file's size, which Settings shows on a model not yet downloaded. */
  downloadBytes: number
  config: MdxNetConfig
}

const MDX_DEFAULTS = { hopLength: 1024, segmentSize: 256, overlap: 0.25 } as const

const MODEL_REPO = 'https://github.com/TRvlvr/model_repo/releases/download/all_public_uvr_models'

export const SEPARATION_MODELS: Record<SeparationModelName, SeparationModel> = {
  Inst_Main: {
    name: 'Inst_Main',
    fileName: 'UVR-MDX-NET-Inst_Main.onnx',
    downloadBytes: 52_786_726,
    partialMd5: '1c56ec0224f1d559c42fd6fd2a67b154',
    config: { ...MDX_DEFAULTS, nFft: 5120, dimF: 2048, compensate: 1.025, primaryStem: 'instrumental' },
  },
  Inst_HQ_3: {
    name: 'Inst_HQ_3',
    fileName: 'UVR-MDX-NET-Inst_HQ_3.onnx',
    downloadBytes: 66_759_214,
    partialMd5: '55657dd70583b0fedfba5f67df11d711',
    config: { ...MDX_DEFAULTS, nFft: 6144, dimF: 3072, compensate: 1.022, primaryStem: 'instrumental' },
  },
  Inst_HQ_4: {
    name: 'Inst_HQ_4',
    fileName: 'UVR-MDX-NET-Inst_HQ_4.onnx',
    downloadBytes: 59_074_342,
    partialMd5: '0f2a6bc5b49d87d64728ee40e23bceb1',
    config: { ...MDX_DEFAULTS, nFft: 5120, dimF: 2560, compensate: 1.019, primaryStem: 'instrumental' },
  },
  Inst_HQ_5: {
    name: 'Inst_HQ_5',
    fileName: 'UVR-MDX-NET-Inst_HQ_5.onnx',
    downloadBytes: 59_074_342,
    partialMd5: 'cb790d0c913647ced70fc6b38f5bea1a',
    config: { ...MDX_DEFAULTS, nFft: 5120, dimF: 2560, compensate: 1.01, primaryStem: 'instrumental' },
  },
  Kim_Inst: {
    name: 'Kim_Inst',
    fileName: 'Kim_Inst.onnx',
    downloadBytes: 66_759_214,
    partialMd5: 'b6bccda408a436db8500083ef3491e8b',
    config: { ...MDX_DEFAULTS, nFft: 7680, dimF: 3072, compensate: 1.02, primaryStem: 'instrumental' },
  },
  Kim_Vocal_2: {
    name: 'Kim_Vocal_2',
    fileName: 'Kim_Vocal_2.onnx',
    downloadBytes: 66_759_214,
    partialMd5: '970b3f9492014d18fefeedfe4773cb42',
    config: { ...MDX_DEFAULTS, nFft: 7680, dimF: 3072, compensate: 1.009, primaryStem: 'vocals' },
  },
  Voc_FT: {
    name: 'Voc_FT',
    fileName: 'UVR-MDX-NET-Voc_FT.onnx',
    downloadBytes: 66_762_490,
    partialMd5: '77d07b2667ddf05b9e3175941b4454a0',
    config: { ...MDX_DEFAULTS, nFft: 7680, dimF: 3072, compensate: 1.021, primaryStem: 'vocals' },
  },
  // A karaoke model: its own output is the Instrumental *with the backing
  // vocals still in it*, so the Vocals Stem it leaves is the lead singer
  // alone. UVR marks it `is_karaoke`; nothing else about it differs.
  Karaoke_2: {
    name: 'Karaoke_2',
    fileName: 'UVR_MDXNET_KARA_2.onnx',
    downloadBytes: 52_786_726,
    partialMd5: '1d64a6d2c30f709b8c9b4ce1366d96ee',
    config: { ...MDX_DEFAULTS, nFft: 5120, dimF: 2048, compensate: 1.065, primaryStem: 'instrumental' },
  },
}

export function modelUrl(model: SeparationModel): string {
  return `${MODEL_REPO}/${model.fileName}`
}

export function isSeparationModelName(value: unknown): value is SeparationModelName {
  return typeof value === 'string' && (SEPARATION_MODEL_NAMES as readonly string[]).includes(value)
}

export const INVALID_SEPARATION_MODEL_MESSAGE = `A Separation Model is one of ${SEPARATION_MODEL_NAMES.join(', ')}.`

/** How many bytes from the end of a model file its `partialMd5` covers. */
export const PARTIAL_MD5_BYTES = 10_000 * 1024
