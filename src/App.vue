<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import { ArrowLeft, ChevronDown, Settings, PanelLeftClose, PanelLeftOpen, Box, CircuitBoard, Download, Bell, ListChecks, ShieldCheck } from 'lucide-vue-next'
import ChatTree from './components/ChatTree.vue'
import ChatDialogs from './components/ChatDialogs.vue'
import TeamCreate from './components/team/TeamCreate.vue'
import { useTeam } from './stores/team'
import CreativeStudio from './pages/CreativeStudio.vue'
import { useCreative } from './stores/creative'
import { useChats } from './stores/chats'
import './tree.css'
import './team.css'
import { useInference } from './stores/inference'
import { useModelStore } from './stores/store'
import { useStudioStore } from './stores/studio'
import { primary, groups, management, modes, creative, creativeWorkspacePaths } from './navigation'
import { pct, gb, used } from './metrics'
import { version } from '../package.json'

const store = useStudioStore()
const ai = useInference()
const modelStore = useModelStore()
const creation = useCreative()
const chats=useChats()
const teams=useTeam()
const route = useRoute()
const main = ref<HTMLElement>()
const s = computed(() => store.snapshot)
const collapsed = computed(() => !!store.settings?.collapsed)
const isSettings = (path:string) => management.some(x => x.path === path)
const managing = computed(() => isSettings(route.path))
const inCreative = computed(() => creativeWorkspacePaths.includes(route.path))
const previous = ref('/')
function active(path:string) {
  return route.path === path || (path === '/' ? modes : path === '/create' ? creative : []).some(x => x.path === route.path)
}
async function toggle() {
  if (store.settings) await store.save({...store.settings, collapsed:!collapsed.value})
}
watch(() => route.path, (path, old) => {
  if (isSettings(path) && !isSettings(old)) previous.value = old
  main.value?.scrollTo(0,0)
  if (creativeWorkspacePaths.includes(path)) creation.monitor()
})
onMounted(()=>{store.start();ai.monitor();modelStore.monitor();teams.monitor();void chats.init();if(inCreative.value)creation.monitor()})
onBeforeUnmount(()=>{store.stop();ai.dispose();modelStore.dispose();creation.dispose();teams.dispose()})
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
        <button class="sidebar-toggle" @click="toggle" :disabled="store.saving || !store.settings" :aria-label="collapsed ? '展開導覽列' : '收合導覽列'" :title="collapsed ? '展開導覽列' : '收合導覽列'">
          <component :is="collapsed ? PanelLeftOpen : PanelLeftClose"/>
        </button>
      </div>
      <template v-if="managing">
        <RouterLink class="side-link back" :to="previous" title="返回" aria-label="返回"><ArrowLeft/><span>返回</span></RouterLink>
        <nav aria-label="設定選單">
          <template v-for="group in groups" :key="group.label">
            <div class="nav-section"><span>{{ group.label }}</span></div>
            <RouterLink v-for="item in group.items" :key="item.path" :to="item.path" :title="item.title" :aria-label="item.title">
              <component :is="item.icon"/><span>{{ item.title }}</span>
            </RouterLink>
          </template>
        </nav>
      </template>
      <template v-else>
        <nav aria-label="主選單">
          <RouterLink v-for="item in primary" :key="item.path" :to="item.path" :class="{chosen:active(item.path)}" :title="item.title" :aria-label="item.title">
            <component :is="item.icon"/><span>{{ item.title }}</span>
          </RouterLink>
          <div v-if="!collapsed" class="library">
            <ChatTree :project="true"/>
            <ChatTree :project="false"/>
          </div>
        </nav>
        <div class="settings-anchor">
          <RouterLink class="side-link" to="/settings" title="設定" aria-label="設定"><Settings/><span>設定</span></RouterLink>
        </div>
      </template>
    </aside>
    <header>
      <RouterLink class="model" to="/models"  :title="ai.active ? ai.status?.name || '已安裝模型' : '查看已安裝模型'"><Box/><span>{{ ai.active ? ai.status?.name : '未載入模型' }}</span><ChevronDown/></RouterLink>
      <RouterLink class="engine" to="/engines" :class="{online:ai.ready}"><CircuitBoard/>{{ ai.ready ? 'CUDA · 運作中' : ai.label }}</RouterLink>
      <div class="top-stats">
        <span>GPU <b>{{ pct(s?.gpuUsage) }}</b></span>
        <span>VRAM <b>{{ gb(used(s?.vramTotal,s?.vramFree)) }}</b></span>
        <span>RAM <b>{{ gb(used(s?.ramTotal,s?.ramFree)) }}</b></span>
      </div>
      <RouterLink class="downloads store-download-status" to="/store" :title="modelStore.downloadLabel">
        <Download aria-hidden="true"/><span>{{ modelStore.downloadLabel }}</span>
      </RouterLink>
    </header>
    <main ref="main">
      <div class="content" :class="{'conversation-content':route.path==='/chat'}">
        <div v-if="chats.error && !chats.modal && route.path!=='/chat'" class="alert">{{ chats.error }}<button @click="chats.error=''">關閉</button></div>
        <div v-if="store.settingsError && !['/settings','/storage'].includes(route.path)" class="alert" role="alert">
          {{ store.settingsError }} <button @click="store.reloadSettings()">重新讀取</button>
        </div>
        <div v-if="ai.status?.error && !['/engines','/models','/chat'].includes(route.path)" class="alert" role="alert">
          {{ ai.status.error }} <RouterLink to="/engines">查看引擎日誌</RouterLink>
        </div>
        <div v-if="chats.backupWarning" role="alert" class="alert">
          對話備份異常，仍可使用程式。{{ chats.backupWarning }}
          <button @click="chats.backupWarning=''">關閉</button>
        </div>
        <CreativeStudio v-if="inCreative" :entry="route.path" />
        <RouterView v-else :key="route.path"/>
      </div>
    </main>
    <footer>
      <span><ShieldCheck/>本機服務{{ store.settings || s ? '運作中' : store.hardwareError ? '無法取得' : '連線中' }}</span>
      <RouterLink to="/tasks"><ListChecks/>執行中 {{ (chats.busy || ai.asking || ai.launching ? 1 : 0) + creation.queue.filter(job => job.status === 'running').length }}</RouterLink>
      <span class="ml-auto"><Bell/>{{ store.settingsError || store.hardwareError || ai.status?.error ? '請查看系統提示' : '無新通知' }}</span>
      <span>v{{ version }}</span>
    </footer>
    <ChatDialogs/>
    <TeamCreate/>
  </div>
</template>
