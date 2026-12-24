<script setup lang="ts">
import { computed } from 'vue'
import { useRoute } from 'vue-router'
import { RefreshCw, ArrowUpRight, HardDrive, Cpu, Gpu, Monitor, CircuitBoard, Thermometer } from 'lucide-vue-next'
import { useStudioStore } from '../stores/studio'
import { metrics, pct, gb, used, ratio, unavailable, clock } from '../metrics'
import HistoryChart from '../components/HistoryChart.vue'

const store = useStudioStore()
const detail = useRoute().path === '/hardware'
const s = computed(() => store.snapshot)
const last = computed(() => store.history.at(-1)?.time)
const support = (v: boolean|null|undefined) => v == null ? unavailable : v ? '可用' : '不可用'
const core = computed(() => s.value?.cores == null || s.value.threads == null ? unavailable :
  s.value.cores + ' 核心 · ' + s.value.threads + ' 執行緒')
const temp = computed(() => s.value?.gpuTemp == null ? unavailable : s.value.gpuTemp + ' °C')
const cards = computed(() => metrics.map(m => {
  const data = s.value
  const percent = data ? m.value(data) : null
  const ram = m.key === 'ram'
  const total = ram ? data?.ramTotal : data?.vramTotal
  const free = ram ? data?.ramFree : data?.vramFree
  const amount = used(total,free)
  const desc = m.key === 'cpu' ? core.value : m.key === 'gpu' ? '溫度 ' + temp.value :
    amount == null ? unavailable : amount.toFixed(1) + ' / ' + gb(total)
  return {...m,percent,desc}
}))
const details = computed(() => [
  { icon:Cpu, title:'處理器', text:s.value?.cpuName?.replaceAll(/\(R\)|\(TM\)/g,'') },
  { icon:Gpu, title:'顯示卡', text:s.value?.gpuName },
  { icon:Monitor, title:'作業系統', text:s.value?.os },
])
</script>

<template>
  <div class="heading row">
    <h1>{{ detail ? '硬體監控' : '首頁總覽' }}</h1>
    <div class="live">
      <i :class="{offline:!s}"/>{{ s && last ? '更新於 ' + clock(last) : store.hardwareError ? '監控中斷' : '偵測硬體中…' }}
      <button aria-label="立即更新" title="立即更新" @click="store.refresh()" :disabled="store.refreshing"><RefreshCw :class="{spin:store.refreshing}"/></button>
    </div>
  </div>
  <div class="alert" role="alert" v-if="store.hardwareError">{{ store.hardwareError }}</div>
  <div class="metrics">
    <section v-for="m in cards" :key="m.key" class="panel metric" :data-metric="m.key" :style="{'--accent':m.color}">
      <div class="metric-label"><component :is="m.icon"/>{{ m.label }}<span>{{ m.name }}</span></div>
      <strong :class="{missing:m.percent == null}">{{ m.percent == null ? (store.refreshing && !store.hardwareError ? '讀取中…' : unavailable) : m.percent.toFixed(1) }}<small v-if="m.percent != null">%</small></strong>
      <div class="track"><div v-if="m.percent != null" :style="{width:m.percent+'%'}"/></div>
      <p><Thermometer v-if="m.key === 'gpu'"/>{{ m.desc }}</p>
    </section>
  </div>
  <div class="dashboard-grid">
    <HistoryChart/>
    <section class="panel specs">
      <div class="row">
        <h2>本機資訊</h2>
        <RouterLink v-if="!detail" to="/hardware">硬體監控<ArrowUpRight/></RouterLink>
      </div>
      <div v-for="item in details" :key="item.title" class="spec">
        <component :is="item.icon"/><div><p>{{ item.title }}</p>{{ item.text || unavailable }}</div>
      </div>
      <div class="spec"><CircuitBoard/><div><p>運算後端</p>
        <div class="backends"><span v-for="key in (['cuda','vulkan'] as const)" :key="key">
          {{ key === 'cuda' ? 'CUDA' : 'Vulkan' }} <b :class="{yes:s?.[key]}">{{ support(s?.[key]) }}</b>
        </span></div>
      </div></div>
    </section>
  </div>
  <section v-if="detail" class="panel memory">
    <h2>記憶體明細</h2>
    <div v-for="(m,i) in [[s?.ramTotal,s?.ramFree],[s?.vramTotal,s?.vramFree]]" :key="i">
      <b>{{ i ? '顯示記憶體 VRAM' : '系統記憶體 RAM' }}</b>
      <span>總計 {{ gb(m[0]) }}</span><span>已用 {{ gb(used(m[0],m[1])) }}</span><span>可用 {{ gb(m[1]) }}</span>
    </div>
    <p>每 {{ store.settings?.interval ?? 2 }} 秒取樣，保留最近 5 分鐘的資料。記憶體用量以總量減去可用量計算。</p>
  </section>
  <section class="panel disks">
    <h2>磁碟空間</h2>
    <div v-if="s?.disks.length" class="drives">
      <div v-for="d in s.disks" :key="d.drive" class="drive">
        <div class="row"><strong><HardDrive/>{{ d.drive.slice(0,2) }}</strong><span>已用 {{ pct(ratio(d.total,d.free)) }}</span></div>
        <div class="track"><div :style="{width:pct(ratio(d.total,d.free))}"/></div>
        <p>可用 {{ gb(d.free) }} <span v-if="detail">／共 {{ gb(d.total) }}</span></p>
      </div>
    </div>
    <p v-else>{{ store.refreshing && !store.hardwareError ? '讀取中…' : unavailable }}</p>
  </section>
</template>
