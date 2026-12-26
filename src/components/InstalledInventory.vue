<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { LibraryBig } from 'lucide-vue-next'

const props = defineProps<{ revision: number }>()
const groups = [
  ['chat', '對話'],
  ['image', '圖片'],
  ['video', '影片'],
  ['threeD', '3D'],
  ['auxiliary', '輔助元件'],
  ['other', '其他'],
] as const
const labels = {
  chatModel: 'GGUF 對話模型',
  studioReady: '工作室可用',
  studioIncomplete: '工作室套件未齊',
  compareOnly: '僅供比較',
  unavailable: '檔案待確認',
} as const
type Entry = {
  name: string
  format: string
  quantization: string
  kind: typeof groups[number][0]
  purpose: string
  availability: keyof typeof labels
  sizeBytes: number | null
  fileCount: number
  problem: string | null
}
const entries = ref<Entry[]>([])
const loading = ref(true)
const error = ref('')
const sections = computed(() => groups.map(([kind, title]) => ({
  kind, title, models: entries.value.filter(entry => entry.kind === kind),
})).filter(section => section.models.length))
const number = new Intl.NumberFormat('zh-TW', { maximumFractionDigits: 2 })

function size(bytes: number) {
  return bytes >= 1e9 ? `${number.format(bytes / 1e9)} GB` : `${number.format(bytes / 1e6)} MB`
}

watch(() => props.revision, async (_, __, onCleanup) => {
  let active = true
  onCleanup(() => { active = false })
  loading.value = true
  error.value = ''
  try {
    const data = await invoke<Entry[]>('installed_inventory')
    if (active) entries.value = data
  } catch (cause) {
    if (active) {
      entries.value = []
      error.value = typeof cause === 'string' ? cause : '請重新整理，或檢查儲存位置。'
    }
  } finally {
    if (active) loading.value = false
  }
}, { immediate: true })
</script>

<template>
  <section class="panel installed-inventory" aria-labelledby="installed-inventory-title" :aria-busy="loading">
    <h2 id="installed-inventory-title"><LibraryBig />共用模型庫</h2>
    <p>依「儲存位置」設定的模型資料夾列出已登記項目。手動匯入的 GGUF 仍在上方操作。</p>
    <p v-if="loading" role="status">正在檢查模型庫…</p>
    <p v-else-if="error" class="warning" role="status">無法取得模型庫清單。{{ error }}</p>
    <p v-else-if="!sections.length" role="status">這個模型庫還沒有登記項目。</p>
    <template v-else>
      <p>「工作室可用」表示目前的工作室流程有支援，且套件檔案齊全。僅供比較的模型無法從工作室選用。</p>
      <details v-for="group in sections" :key="group.kind" class="inventory-group">
        <summary>{{ group.title }} <small>{{ group.models.length }} 項</small></summary>
        <ul class="inventory-list">
          <li v-for="(entry, index) in group.models" :key="index">
            <div class="inventory-item-title">
              <strong>{{ entry.name }}</strong>
              <span class="inventory-status" :class="entry.availability">{{ labels[entry.availability] }}</span>
            </div>
            <p>{{ entry.purpose }}</p>
            <small v-if="entry.format || entry.quantization || entry.sizeBytes !== null">
              {{ [entry.format.toUpperCase(), entry.quantization, entry.sizeBytes !== null ? size(entry.sizeBytes) : '', entry.fileCount > 1 ? `${entry.fileCount} 個檔案` : ''].filter(Boolean).join(' · ') }}
            </small>
            <p v-if="entry.problem" class="warning">{{ entry.problem }}</p>
          </li>
        </ul>
      </details>
    </template>
  </section>
</template>

<style scoped>
.inventory-group { margin-top: 10px; border: 1px solid var(--border); border-radius: 8px; }
.inventory-group summary { cursor: pointer; padding: 9px 12px; font-weight: 550; }
.inventory-group summary small { margin-left: 6px; }
.inventory-list { margin: 0; padding: 0 12px; list-style: none; }
.inventory-list li { padding: 10px 0; border-top: 1px solid var(--border); }
.inventory-item-title { display: flex; align-items: baseline; flex-wrap: wrap; gap: 4px 10px; }
.inventory-item-title strong { min-width: 0; overflow-wrap: anywhere; }
.inventory-status { color: var(--muted); font-size: 12px; }
.inventory-status.studioReady { color: var(--mint); }
.inventory-status.studioIncomplete, .inventory-status.unavailable { color: #ffb792; }
.installed-inventory .inventory-list p { margin: 3px 0; }
</style>
