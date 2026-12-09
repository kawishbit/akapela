/**
 * Cover art: what the Track shows in the library and the only colour on the
 * Sing screen. This module knows the shapes and types of cover files; writing
 * one into a Track's directory belongs to `tracks`.
 */

/** Every cover the app serves, and how it says what it is. Nothing else is written. */
export const COVER_TYPES: Record<string, string> = {
  svg: 'image/svg+xml',
  png: 'image/png',
  jpg: 'image/jpeg',
  jpeg: 'image/jpeg',
  webp: 'image/webp',
}

/** How the app answers when it serves a cover file. */
export function coverContentType(coverPath: string): string {
  const ext = coverPath.split('.').pop()?.toLowerCase() ?? ''
  return COVER_TYPES[ext] ?? 'application/octet-stream'
}

/** The cover files in a Track directory are all named this, with the type as the extension. */
export const COVER_BASENAME = 'cover'

/** Content types that say nothing, so the URL is the better guess at what arrived. */
const UNTYPED = ['', 'application/octet-stream', 'binary/octet-stream']

/**
 * The extension a cover fetched over HTTP is stored under, or undefined when
 * what arrived is not an image Akapela serves. A host that named a type is
 * believed: art that says it is HTML is an error page, not artwork.
 */
export function coverExtension(contentType: string, url: string): string | undefined {
  const named = Object.keys(COVER_TYPES).find(ext => COVER_TYPES[ext] === contentType && ext !== 'jpeg')
  if (named) return named
  if (!UNTYPED.includes(contentType)) return undefined
  const suffix = url.split('?')[0]!.split('.').pop()?.toLowerCase() ?? ''
  const ext = suffix === 'jpeg' ? 'jpg' : suffix
  return ext in COVER_TYPES && ext !== 'jpeg' ? ext : undefined
}

/** What the Track screen says when a file the singer picked will not do as cover art. */
export const UNSUPPORTED_COVER_MESSAGE = 'Cover art must be a PNG, JPEG, or WebP image'

/** Each image type a singer can upload, by the bytes it starts with. */
const UPLOAD_SIGNATURES: { ext: string, matches: (bytes: Uint8Array) => boolean }[] = [
  { ext: 'png', matches: b => startsWith(b, [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) },
  { ext: 'jpg', matches: b => startsWith(b, [0xFF, 0xD8, 0xFF]) },
  // RIFF, a four-byte length, then WEBP.
  { ext: 'webp', matches: b => startsWith(b, [0x52, 0x49, 0x46, 0x46]) && startsWith(b.subarray(8), [0x57, 0x45, 0x42, 0x50]) },
]

/**
 * The extension an uploaded cover is stored under, or undefined when the file
 * is not one. Judged by the bytes rather than the name or the type the
 * browser sent, since the stored extension is what the cover is later served
 * as. SVG is deliberately absent even though generated placeholders are SVG:
 * one from outside can carry script, and the app would be serving it as its own.
 */
export function uploadedCoverExtension(bytes: Uint8Array): string | undefined {
  return UPLOAD_SIGNATURES.find(signature => signature.matches(bytes))?.ext
}

function startsWith(bytes: Uint8Array, prefix: number[]): boolean {
  return bytes.length >= prefix.length && prefix.every((byte, i) => bytes[i] === byte)
}

/**
 * Generated placeholder cover art for Tracks that have no artwork yet. Nearly
 * colourless by design (DESIGN.md §8): a purple-black tile, in the shades of the
 * app's own grounds, whose shade is derived from the title,
 * with the title's first letter set large in muted lavender.
 */
export function placeholderCoverSvg(title: string): string {
  const initial = escapeXml((title.trim()[0] ?? '?').toUpperCase())
  // Spread titles across a handful of ground shades so a grid of placeholders
  // is not a single flat block.
  const shades = ['#1c1528', '#211932', '#261d39', '#2c2241', '#322749']
  const shade = shades[hash(title) % shades.length]
  return [
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" width="512" height="512">',
    `<rect width="512" height="512" fill="${shade}"/>`,
    '<text x="256" y="256" fill="#a99cc0" font-family="Figtree, Helvetica Neue, Helvetica, Arial, sans-serif"',
    ` font-size="288" font-weight="700" text-anchor="middle" dominant-baseline="central">${initial}</text>`,
    '</svg>',
    '',
  ].join('\n')
}

function hash(s: string): number {
  let h = 0
  for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) >>> 0
  return h
}

function escapeXml(s: string): string {
  return s
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
}
