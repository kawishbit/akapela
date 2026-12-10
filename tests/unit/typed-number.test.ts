import { describe, expect, it } from 'vitest'
import { clampTyped, parseTypedNumber } from '../../app/utils/typed-number'

describe('parseTypedNumber', () => {
  it('reads a plain number', () => {
    expect(parseTypedNumber('120')).toBe(120)
    expect(parseTypedNumber(' 85 ')).toBe(85)
  })

  it('ignores the unit', () => {
    expect(parseTypedNumber('120%')).toBe(120)
    expect(parseTypedNumber('-3 st')).toBe(-3)
    expect(parseTypedNumber('+2st')).toBe(2)
    expect(parseTypedNumber('800 Hz')).toBe(800)
  })

  it('reads a decimal comma or point', () => {
    expect(parseTypedNumber('1,5')).toBe(1.5)
    expect(parseTypedNumber('1.5')).toBe(1.5)
  })

  it('reads k as thousands', () => {
    expect(parseTypedNumber('5k')).toBe(5000)
    expect(parseTypedNumber('2,5 kHz')).toBe(2500)
  })

  it('gives null when nothing was typed', () => {
    expect(parseTypedNumber('')).toBeNull()
    expect(parseTypedNumber('loud')).toBeNull()
    expect(parseTypedNumber('-')).toBeNull()
  })
})

describe('clampTyped', () => {
  it('holds a value inside the range', () => {
    expect(clampTyped(300, 50, 150)).toBe(150)
    expect(clampTyped(10, 50, 150)).toBe(50)
    expect(clampTyped(90, 50, 150)).toBe(90)
  })
})
