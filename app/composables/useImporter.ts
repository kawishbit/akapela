import { uploadExtension } from '~~/shared/upload'
import { youtubeVideoId } from '~~/shared/youtube'
import { parsePlaylistLink, playlistUrl, unsupportedYoutubeList, type PlaylistLink } from '~~/shared/playlist-link'
import { failure } from '~~/shared/error-codes'
import type { ErrorText } from '~/utils/errors'

/**
 * Bringing songs into the Library, from anywhere: the header's search box, the
 * Import dialog, Tonight's first-run card, the empty Library, and a drop
 * anywhere on the window. One shared state, so a file dropped on Tonight shows
 * its progress and its error in the same place a link pasted in the header
 * does, and every way in behaves the same.
 *
 * The requests are the ones the Library page always made. Nothing new on the
 * server, no new Job kind.
 */
export function useImporter() {
  const { t } = useI18n()
  const { refresh: refreshJobs } = useJobs()
  const dialogOpen = useState<boolean>('akapela-import-dialog', () => false)
  const uploading = useState<number>('akapela-import-uploading', () => 0)
  const importingLink = useState<boolean>('akapela-import-link', () => false)
  const error = useState<ErrorText | null>('akapela-import-error', () => null)

  const libraryVersion = useState<number>('akapela-library-version', () => 0)

  /** Tells every Library on screen (`useLibrary`) that a Track arrived, and wakes the Jobs badge. */
  async function refreshLibrary() {
    libraryVersion.value++
    await refreshJobs()
  }

  async function upload(files: Iterable<File>) {
    error.value = null
    const failures: ErrorText[] = []
    for (const file of files) {
      uploading.value++
      try {
        const form = new FormData()
        form.append('file', file, file.name)
        await $fetch('/api/tracks', { method: 'POST', body: form })
        // Show each Track as soon as it exists rather than after the whole batch.
        await refreshLibrary()
      }
      catch (failed) {
        const { message, details } = describeError(failed, t)
        failures.push({ message: t('library.uploadFailed', { file: file.name, reason: message }), details })
      }
      finally {
        uploading.value--
      }
    }
    if (failures.length) {
      error.value = {
        message: failures.map(f => f.message).join('\n'),
        details: failures.map(f => f.details).filter(Boolean).join('\n\n') || null,
      }
    }
    return failures.length === 0
  }

  /**
   * A drop on the window. Anything unsupported is refused by name rather than
   * silently ignored, and a mixed drop imports none of it rather than some.
   * A dropped folder arrives as a zero-byte entry with no extension, which
   * `uploadExtension` refuses along with everything else unsupported.
   */
  async function drop(files: File[]) {
    const refused = files.filter(file => !uploadExtension(file.name))
    if (refused.length) {
      const reason = describeFailure(failure('unsupportedUpload'), null, t).message
      error.value = errorText(refused.map(file => t('library.uploadFailed', { file: file.name, reason })).join('\n'))
      return false
    }
    return upload(files)
  }

  async function openPlaylist(playlist: PlaylistLink) {
    dialogOpen.value = false
    await navigateTo({ path: '/import/playlist', query: { url: playlistUrl(playlist) } })
  }

  /**
   * A pasted link. A playlist or album is many Tracks, so it opens the
   * checklist rather than creating one; a single YouTube video is imported
   * straight away. Resolves to whether it was accepted, and leaves the reason
   * in `error` when it was not.
   */
  async function importLink(url: string): Promise<boolean> {
    error.value = null
    const playlist = parsePlaylistLink(url)
    if (playlist) {
      await openPlaylist(playlist)
      return true
    }
    if (unsupportedYoutubeList(url) && !youtubeVideoId(url)) {
      error.value = describeFailure(failure('unsupportedYoutubeList'), null, t)
      return false
    }
    if (!youtubeVideoId(url)) {
      error.value = describeFailure(failure('invalidYoutubeUrl'), null, t)
      return false
    }
    importingLink.value = true
    try {
      await $fetch('/api/tracks', { method: 'POST', body: { url } })
      await refreshLibrary()
      return true
    }
    catch (failed) {
      error.value = describeError(failed, t)
      return false
    }
    finally {
      importingLink.value = false
    }
  }

  return {
    dialogOpen,
    uploading: computed(() => uploading.value > 0),
    importingLink: computed(() => importingLink.value),
    error,
    upload,
    drop,
    importLink,
    openPlaylist,
    open: () => {
      error.value = null
      dialogOpen.value = true
    },
    close: () => {
      dialogOpen.value = false
    },
  }
}

