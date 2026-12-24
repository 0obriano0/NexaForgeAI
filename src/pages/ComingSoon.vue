<script setup lang="ts">
import { useRoute } from 'vue-router'
import { navigation } from '../navigation'
const page = navigation.find(x => x.path === useRoute().path)!
</script>
<template>
  <h1>{{ page.path === '/knowledge' ? '私人知識庫' : page.title }}</h1>
  <section class="empty-state panel">
    <component :is="page.icon"/>
    <h2>{{ page.title }}開發中</h2>
    <p>目前可查看即時硬體資訊，或調整本機設定。</p>
    <RouterLink class="button" to="/">回到新對話</RouterLink>
  </section>
</template>
