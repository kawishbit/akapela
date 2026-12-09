import type { Directive } from 'vue'

/**
 * `v-range-fill`: keeps `--range-fill` on a range input in step with its value,
 * so `range-neon` can paint the gradient up to the thumb. It runs on mount, on
 * every re-render (a value bound from state, like the playback position), and
 * on the singer's own drag, which can move the thumb before any state changes.
 */
function sync(el: HTMLInputElement) {
  el.style.setProperty('--range-fill', rangeFillPercent(Number(el.value), Number(el.min || 0), Number(el.max || 100)))
}

const onInput = (event: Event) => sync(event.target as HTMLInputElement)

const rangeFill: Directive<HTMLInputElement> = {
  mounted(el) {
    sync(el)
    el.addEventListener('input', onInput)
  },
  updated: sync,
  beforeUnmount(el) {
    el.removeEventListener('input', onInput)
  },
  getSSRProps: () => ({}),
}

export default defineNuxtPlugin((nuxtApp) => {
  nuxtApp.vueApp.directive('range-fill', rangeFill)
})
