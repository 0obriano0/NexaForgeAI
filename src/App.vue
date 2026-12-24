<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import { PanelLeftClose, PanelLeftOpen, Box, CircuitBoard, Download, Bell, ListChecks, ShieldCheck } from 'lucide-vue-next'
import { useStudioStore } from './stores/studio'
import { navigation } from './navigation'
import { pct, gb, used } from './metrics'
import { version } from '../package.json'

const store = useStudioStore()
const route = useRoute()
const main = ref<HTMLElement>()
const s = computed(() => store.snapshot)
const narrow = window.matchMedia('(max-width: 970px)')
const compact = ref(narrow.matches)
const override = ref<boolean>()
const collapsed = computed(() => override.value ?? (compact.value || !!store.settings?.collapsed))
const onResize = () => { compact.value = narrow.matches; override.value = undefined }
async function toggle() {
  const next = !collapsed.value
  if (compact.value || !store.settings) override.value = next
  else if (await store.save({...store.settings, collapsed:next})) override.value = undefined
}
watch(() => route.path, () => {
  if (compact.value) override.value = undefined
  main.value?.scrollTo(0,0)
})
onMounted(() => { store.start(); narrow.addEventListener('change', onResize) })
onBeforeUnmount(() => { store.stop(); narrow.removeEventListener('change', onResize) })
</script>

<template>
  <div class="shell" :class="{ collapsed }">
    <aside>
      <div class="brand">
        <svg width="31" height="31" viewBox="0 0 32 32" aria-hidden="true">
          <path fill="#6497ff" d="M2 29V7L9 3V25Z"/><path fill="#7957f6" d="M23 7L30 3V25L23 29Z"/>
          <path fill="#aa94ff" d="M2 7L9 3L30 25L23 29Z"/>
        </svg>
        <strong>NexaForge <span>AI</span></strong>
      </div>
      <nav aria-label="主選單">
        <template v-for="(item, i) in navigation" :key="item.path">
          <div v-if="[1,8,11].includes(i)" class="nav-section"><span>{{ i === 1 ? '工作室' : i === 8 ? '模型與引擎' : '管理' }}</span></div>
          <RouterLink :to="item.path" :title="item.title" :aria-label="item.title">
            <component :is="item.icon"/><span>{{ item.title }}</span>
          </RouterLink>
        </template>
      </nav>
      <button class="sidebar-toggle" @click="toggle" :disabled="store.saving" :aria-label="collapsed ? '展開導覽列' : '收合導覽列'" :title="collapsed ? '展開導覽列' : '收合導覽列'">
        <component :is="collapsed ? PanelLeftOpen : PanelLeftClose"/><span>收合導覽列</span>
      </button>
    </aside>
    <header>
      <div class="model"><Box/>未載入模型</div>
      <div class="engine"><CircuitBoard/>引擎未啟動</div>
      <div class="top-stats">
        <span>GPU <b>{{ pct(s?.gpuUsage) }}</b></span>
        <span>VRAM <b>{{ gb(used(s?.vramTotal,s?.vramFree)) }}</b></span>
        <span>RAM <b>{{ gb(used(s?.ramTotal,s?.ramFree)) }}</b></span>
      </div>
      <div class="downloads" title="背景下載"><Download/>無下載</div>
    </header>
    <main ref="main">
      <div class="content">
        <div v-if="store.settingsError && route.path !== '/settings'" class="alert" role="alert">
          {{ store.settingsError }} <button @click="store.reloadSettings()">重新讀取</button>
        </div>
        <RouterView :key="route.path"/>
      </div>
    </main>
    <footer>
      <span><ShieldCheck/>本機服務{{ store.settings || s ? '運作中' : store.hardwareError ? '無法取得' : '連線中' }}</span>
      <span><ListChecks/>執行中 0</span>
      <span class="ml-auto"><Bell/>{{ store.settingsError || store.hardwareError ? '請查看系統提示' : '無新通知' }}</span>
      <span>v{{ version }}</span>
    </footer>
  </div>
</template>
