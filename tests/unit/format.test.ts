import { describe, expect, test } from 'vitest'
import { LATENCY_NUDGE_MS_MAX, LATENCY_NUDGE_MS_MIN } from '../../shared/take'
import { formatMegabytes, formatDuration, formatShortDate, formatGain, formatLatencyNudge, formatLowpassHz, formatLyricsOffset, formatPitch, formatReverbAmount, formatStemLevel, formatTempo } from '../../app/utils/format'

describe('formatPitch', () => {
  test('shows whole semitones with an explicit sign', () => {
    expect(formatPitch(0, 'en')).toBe('0 st')
    expect(formatPitch(2, 'en')).toBe('+2 st')
    expect(formatPitch(-12, 'en')).toBe('-12 st')
  })

  test('shows one decimal when pitch follows tempo', () => {
    expect(formatPitch(-3.157, 'en')).toBe('-3.2 st')
    expect(formatPitch(1.96, 'en')).toBe('+2.0 st')
  })
})

describe('formatTempo', () => {
  test('shows a percentage', () => {
    expect(formatTempo(100)).toBe('100%')
    expect(formatTempo(85)).toBe('85%')
  })
})

describe('formatStemLevel', () => {
  test('shows a whole percentage of as separated', () => {
    expect(formatStemLevel(0)).toBe('0%')
    expect(formatStemLevel(0.3)).toBe('30%')
    expect(formatStemLevel(0.555)).toBe('56%')
    expect(formatStemLevel(1)).toBe('100%')
  })
})

describe('formatReverbAmount', () => {
  test('shows a percentage', () => {
    expect(formatReverbAmount(0)).toBe('0%')
    expect(formatReverbAmount(42)).toBe('42%')
    expect(formatReverbAmount(100)).toBe('100%')
  })
})

describe('formatLowpassHz', () => {
  test('shows Hz below 1000', () => {
    expect(formatLowpassHz(200, 'Off', 'en')).toBe('200 Hz')
    expect(formatLowpassHz(999, 'Off', 'en')).toBe('999 Hz')
  })

  test('shows kHz at 1000 and above, one decimal unless whole', () => {
    expect(formatLowpassHz(1000, 'Off', 'en')).toBe('1 kHz')
    expect(formatLowpassHz(1500, 'Off', 'en')).toBe('1.5 kHz')
    expect(formatLowpassHz(8000, 'Off', 'en')).toBe('8 kHz')
  })

  test('reads as Off at the bypass value', () => {
    expect(formatLowpassHz(20000, 'Off', 'en')).toBe('Off')
  })
})

describe('formatLyricsOffset', () => {
  test('shows tenths of a second with an explicit sign', () => {
    expect(formatLyricsOffset(0, 'en')).toBe('0.0 s')
    expect(formatLyricsOffset(300, 'en')).toBe('+0.3 s')
    expect(formatLyricsOffset(-1500, 'en')).toBe('-1.5 s')
    expect(formatLyricsOffset(10000, 'en')).toBe('+10.0 s')
  })
})

describe('formatLatencyNudge', () => {
  test('shows milliseconds with an explicit sign', () => {
    expect(formatLatencyNudge(0)).toBe('0 ms')
    expect(formatLatencyNudge(80)).toBe('+80 ms')
    expect(formatLatencyNudge(-40)).toBe('-40 ms')
  })

  test('still reads as milliseconds at the far ends of the range', () => {
    expect(formatLatencyNudge(LATENCY_NUDGE_MS_MAX)).toBe('+5000 ms')
    expect(formatLatencyNudge(LATENCY_NUDGE_MS_MIN)).toBe('-5000 ms')
  })
})

describe('formatGain', () => {
  test('shows a linear gain as a percentage of unity', () => {
    expect(formatGain(1)).toBe('100%')
    expect(formatGain(0)).toBe('0%')
    expect(formatGain(1.5)).toBe('150%')
  })
})

describe('formatDuration', () => {
  test('shows minutes and zero-padded seconds', () => {
    expect(formatDuration(0)).toBe('0:00')
    expect(formatDuration(5_000)).toBe('0:05')
    expect(formatDuration(213_400)).toBe('3:33')
  })

  test('adds hours when a Track is an hour or longer', () => {
    expect(formatDuration(3_600_000)).toBe('1:00:00')
    expect(formatDuration(3_725_000)).toBe('1:02:05')
  })

  test('is a placeholder while the duration is unknown', () => {
    expect(formatDuration(null)).toBe('--:--')
    expect(formatDuration(undefined)).toBe('--:--')
  })
})

describe('formatMegabytes', () => {
  test('shows megabytes to one decimal under 10 MB', () => {
    expect(formatMegabytes(0, 'en')).toBe('0.0 MB')
    expect(formatMegabytes(5.5 * 1024 * 1024, 'en')).toBe('5.5 MB')
  })

  test('rounds to whole megabytes from 10 MB up, matching two Stems at ADR 0005\'s rates', () => {
    expect(formatMegabytes(162 * 1024 * 1024, 'en')).toBe('162 MB')
  })
})

describe('numbers in the chosen Language', () => {
  test('Indonesian writes a decimal comma', () => {
    expect(formatPitch(-3.157, 'id')).toBe('-3,2 st')
    expect(formatLyricsOffset(-1500, 'id')).toBe('-1,5 s')
    expect(formatLowpassHz(1500, 'Mati', 'id')).toBe('1,5 kHz')
    expect(formatMegabytes(1.5 * 1024 * 1024, 'id')).toBe('1,5 MB')
  })

  test('without grouping a whole number', () => {
    expect(formatLowpassHz(999, 'Mati', 'id')).toBe('999 Hz')
    expect(formatMegabytes(1234 * 1024 * 1024, 'id')).toBe('1234 MB')
  })
})

describe('formatShortDate', () => {
  const now = new Date(2026, 11, 11, 21, 30).getTime()

  test('says only the time for today', () => {
    const at = new Date(2026, 11, 11, 18, 35).getTime()
    expect(formatShortDate(at, 'en-US', now)).toBe(new Date(at).toLocaleTimeString('en-US', { timeStyle: 'short' }))
    expect(formatShortDate(at, 'en-US', now)).not.toContain('Dec')
  })

  test('adds the day earlier this year, without the year', () => {
    const text = formatShortDate(new Date(2026, 2, 4, 9, 5).getTime(), 'en-US', now)
    expect(text).toContain('Mar 4')
    expect(text).not.toContain('2026')
  })

  test('gives the full date before this year', () => {
    expect(formatShortDate(new Date(2025, 2, 4).getTime(), 'en-US', now)).toContain('2025')
  })
})
