/**
 * Whether what was typed into the header's box is a link to import rather
 * than words to search the Library for. Generous on purpose: anything that
 * reads as a URL is offered as an import, and the importer says plainly what
 * it cannot take, which is kinder than searching the Library for "https".
 */
export function looksLikeLink(text: string): boolean {
  return /^(?:https?:\/\/|www\.|youtu\.be\/|(?:m\.|music\.)?youtube\.com\/|open\.spotify\.com\/)/i.test(text.trim())
}
