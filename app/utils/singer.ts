/**
 * A singer's colour: the same name always gets the same hue, so Maya is the
 * same colour on Tonight, in Next up and on the Sing screen without anyone
 * choosing one. Names are compared trimmed and case-blind.
 */
export function singerHue(name: string): number {
  let hash = 0
  for (const char of name.trim().toLowerCase()) hash = (hash * 31 + char.codePointAt(0)!) >>> 0
  return hash % 360
}

/** The letter on a singer's avatar: the first one of their name, as written. */
export function singerInitial(name: string): string {
  const first = [...name.trim()][0]
  return first ? first.toLocaleUpperCase() : '?'
}
