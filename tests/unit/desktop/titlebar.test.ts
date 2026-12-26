import { describe, expect, it } from 'vitest'
import { appMenuPosition, MAC_TRAFFIC_LIGHT_POSITION, titleBarWindowOptions } from '../../../desktop/src/titlebar'

describe('titleBarWindowOptions', () => {
  it('insets the native traffic lights into the content on macOS rather than removing the frame', () => {
    expect(titleBarWindowOptions('darwin')).toEqual({
      titleBarStyle: 'hiddenInset',
      trafficLightPosition: MAC_TRAFFIC_LIGHT_POSITION,
    })
  })

  it('removes the frame entirely on Windows and Linux, for TitleBar.vue to replace', () => {
    expect(titleBarWindowOptions('win32')).toEqual({ frame: false })
    expect(titleBarWindowOptions('linux')).toEqual({ frame: false })
  })
})

describe('appMenuPosition', () => {
  it('scales the CSS-pixel anchor by the page zoom into window DIPs', () => {
    expect(appMenuPosition(24, 56, 1)).toEqual({ x: 24, y: 56 })
    expect(appMenuPosition(24, 56, 1.25)).toEqual({ x: 30, y: 70 })
    expect(appMenuPosition(10.4, 10.6, 1)).toEqual({ x: 10, y: 11 })
  })

  it('leaves the position to Electron when the renderer sends something that is not a finite number', () => {
    expect(appMenuPosition('24', 56, 1)).toBeUndefined()
    expect(appMenuPosition(24, undefined, 1)).toBeUndefined()
    expect(appMenuPosition(Number.NaN, 56, 1)).toBeUndefined()
    expect(appMenuPosition(24, Number.POSITIVE_INFINITY, 1)).toBeUndefined()
  })
})
