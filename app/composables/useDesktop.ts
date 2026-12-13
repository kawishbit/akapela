/**
 * Whether this is the Desktop App, and the little the shell can do that a
 * browser cannot.
 *
 * The bridge is only there when Akapela is running in its own window
 * (`desktop/src/preload.cts`); in a browser — including a browser pointed at a
 * compose instance — everything here is inert and the controls that depend on
 * it are simply absent. Nothing else in the app should reach for
 * `window.akapela`.
 */
export function useDesktop() {
  const bridge = shallowRef<AkapelaDesktopBridge | null>(null)
  const libraryDir = ref<string | null>(null)
  const update = ref<DesktopUpdate | null>(null)
  const server = ref<DesktopServer | null>(null)
  const maximized = ref(false)
  let unsubscribeMaximized: (() => void) | undefined

  onMounted(async () => {
    // Server-rendered first, so this can only be answered in the browser.
    const found = window.akapela
    if (!found) return
    bridge.value = found
    libraryDir.value = await found.libraryDir().catch(() => null)
    update.value = await found.update().catch(() => null)
    server.value = await found.server().catch(() => null)
    maximized.value = await found.isWindowMaximized().catch(() => false)
    unsubscribeMaximized = found.onWindowMaximizedChange((value) => { maximized.value = value })
  })

  // Registered here rather than inside the `onMounted` callback above, so it
  // still fires even though that callback returns before the `await`s above
  // it settle — a hook is only ever picked up during the synchronous part of
  // setup.
  onUnmounted(() => unsubscribeMaximized?.())

  /**
   * Opens the native folder picker. Resolves to what happened, so the page can
   * say why a folder was refused; on success the shell restarts the server and
   * the window comes back on the new library on its own.
   */
  async function chooseLibraryDir(): Promise<DesktopLibraryChange | null> {
    const found = bridge.value
    if (!found) return null
    const result = await found.chooseLibraryDir()
    if (result.ok) libraryDir.value = result.dir
    return result
  }

  return {
    isDesktop: computed(() => bridge.value !== null),
    platform: computed(() => bridge.value?.platform ?? null),
    version: computed(() => bridge.value?.version ?? null),
    libraryDir,
    update,
    /** Which Akapela this window is showing; null in a browser. */
    server,
    maximized,
    chooseLibraryDir,
    revealLibraryDir: () => bridge.value?.revealLibraryDir(),
    /** Stops offering an Update the singer skipped. The shell remembers it across launches. */
    async skipUpdate(version: string) {
      await bridge.value?.skipUpdate(version)
      update.value = null
    },
    /** Looks for an Update now, ignoring the switch and anything skipped. */
    checkForUpdateNow: () => bridge.value?.checkForUpdateNow(),
    automaticUpdateChecks: async () => await bridge.value?.automaticUpdateChecks() ?? true,
    setAutomaticUpdateChecks: (enabled: boolean) => bridge.value?.setAutomaticUpdateChecks(enabled),
    /** How this build takes an Update: installs it itself, or opens the download page. */
    updateInstallMode: async () => await bridge.value?.updateInstallMode() ?? 'link',
    installUpdate: () => bridge.value?.installUpdate(),
    restartToUpdate: () => bridge.value?.restartToUpdate(),
    updateInstallState: async () => await bridge.value?.updateInstallState() ?? { state: 'idle' } as DesktopUpdateInstallState,
    onUpdateInstallStateChange: (listener: (state: DesktopUpdateInstallState) => void) =>
      bridge.value?.onUpdateInstallStateChange(listener),
    openExternal: (url: string) => bridge.value?.openExternal(url),
    /** Swaps this page for the shell's server choice; picking another server restarts the app. */
    changeServer: () => bridge.value?.changeServer(),
    minimizeWindow: () => bridge.value?.minimizeWindow(),
    toggleMaximizeWindow: () => bridge.value?.toggleMaximizeWindow(),
    closeWindow: () => bridge.value?.closeWindow(),
    /** Opens File, Edit, View, Window and Help with the menu's corner at (x, y), in CSS pixels. */
    showAppMenu: (x: number, y: number) => bridge.value?.showAppMenu(x, y),
  }
}
