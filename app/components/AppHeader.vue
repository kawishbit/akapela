<script setup lang="ts">
/**
 * The page header in a browser tab, which keeps its own chrome. Where Akapela
 * draws its own title bar the same navigation lives in that bar instead
 * (`TitleBar.vue`), so this one steps aside.
 */
const { t } = useI18n()
</script>

<template>
  <header class="sticky top-0 z-30 flex items-center gap-4 bg-ground/90 px-6 py-4 backdrop-blur">
    <NuxtLink
      to="/"
      class="flex shrink-0 items-center gap-2.5 rounded-[10px] font-extrabold tracking-tight"
      :aria-label="t('nav.home')"
    >
      <img
        src="/logo.svg"
        alt=""
        class="size-8 rounded-[8px] shadow-glow"
      >
      <span class="hidden text-lg lg:inline">Akapela</span>
    </NuxtLink>
    <AppNav class="sm:ml-[18px]" />
  </header>
</template>
