import { describe, expect, test } from 'vitest'
import { looksLikeLink } from '../../app/utils/import-link'

describe('looksLikeLink', () => {
  test('reads links to import as links', () => {
    expect(looksLikeLink('https://www.youtube.com/watch?v=abc')).toBe(true)
    expect(looksLikeLink('  http://example.com ')).toBe(true)
    expect(looksLikeLink('youtu.be/abc')).toBe(true)
    expect(looksLikeLink('youtube.com/watch?v=abc')).toBe(true)
    expect(looksLikeLink('music.youtube.com/playlist?list=x')).toBe(true)
    expect(looksLikeLink('open.spotify.com/playlist/x')).toBe(true)
    expect(looksLikeLink('www.youtube.com/watch?v=abc')).toBe(true)
  })

  test('reads anything else as words to search for', () => {
    expect(looksLikeLink('harbour lights')).toBe(false)
    expect(looksLikeLink('youtube')).toBe(false)
    expect(looksLikeLink('')).toBe(false)
  })
})
