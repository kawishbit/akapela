/**
 * Tonight, the Library and Jobs: the three tabs, which is current, and what
 * each badge counts. Shared by the header's tabs and the phone's bottom bar,
 * so both always agree.
 *
 * Tonight counts who is waiting in the Queue; Jobs counts what is queued or
 * running. Both badges hide at zero. Neither polls on its own account: the
 * Queue asks on arrival, on navigation and on focus (`useQueue`), and Jobs
 * shares the Jobs page's poll (`useJobs`).
 */
export function useNavTabs() {
  const { t } = useI18n()
  const route = useRoute()
  const { count, refresh: refreshQueue } = useQueue()
  const { activeCount, refresh: refreshJobs } = useJobs()

  watch(() => route.path, () => {
    void refreshQueue()
    void refreshJobs()
  })

  const badge = (n: number) => (n > 99 ? '99+' : n > 0 ? String(n) : null)

  const tabs = computed(() => [
    {
      id: 'tonight' as const,
      to: '/',
      name: t('nav.tonight'),
      label: count.value ? t('nav.tonightCount', { count: count.value }, count.value) : t('nav.tonight'),
      badge: badge(count.value),
      active: route.path === '/',
    },
    {
      id: 'library' as const,
      to: '/library',
      name: t('nav.library'),
      label: t('nav.library'),
      badge: null,
      // A Track, its Takes and a Playlist Import are all part of the Library.
      active: route.path === '/library' || route.path.startsWith('/tracks/') || route.path.startsWith('/import/'),
    },
    {
      id: 'jobs' as const,
      to: '/jobs',
      name: t('nav.jobs'),
      label: activeCount.value ? t('jobsLink.labelActive', { count: activeCount.value }) : t('jobsLink.label'),
      badge: badge(activeCount.value),
      active: route.path === '/jobs',
    },
  ])

  return { tabs }
}
