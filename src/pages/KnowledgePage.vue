<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { FilePlus2, FolderPlus, LibraryBig, Plus, RefreshCw } from 'lucide-vue-next'
import { useKnowledge } from '../stores/knowledge'

const kb = useKnowledge()
const name = ref('')
const selectedId = ref<number | null>(null)
const notice = ref('')
const selected = computed(() => kb.bases?.find(base => base.id === selectedId.value))
const report = computed(() => selected.value ? kb.reports.get(selected.value.id) : undefined)

watch(() => kb.bases, bases => {
  if (!bases?.some(base => base.id === selectedId.value)) selectedId.value = bases?.[0]?.id ?? null
}, { immediate: true })
watch(selectedId, () => { notice.value = '' })
onMounted(() => { void kb.load() })

async function create() {
  notice.value = ''
  const base = await kb.create(name.value)
  if (!base) return
  selectedId.value = base.id
  name.value = ''
}

async function importFiles(folder: boolean) {
  if (!selected.value) return
  notice.value = ''
  const result = await kb.importFiles(selected.value.id, folder)
  if (result === null) notice.value = '已取消匯入。'
}

async function refresh() {
  if (!selected.value) return
  notice.value = ''
  await kb.refresh(selected.value.id)
}
</script>

<template>
  <div class="knowledge-page">
    <div class="knowledge-heading"><LibraryBig aria-hidden="true" /><h1>私人知識庫</h1></div>
    <p class="knowledge-intro">整理本機資料，聊天時可選用其中一座知識庫並查閱引用原文。</p>

    <section class="panel knowledge-panel" aria-labelledby="knowledge-create-heading">
      <h2 id="knowledge-create-heading">建立知識庫</h2>
      <form class="knowledge-create" @submit.prevent="create">
        <input v-model="name" type="text" aria-label="知識庫名稱" placeholder="輸入知識庫名稱" :disabled="kb.pending" />
        <button type="submit" class="button primary" :disabled="kb.pending || !name.trim()"><Plus aria-hidden="true" />建立知識庫</button>
      </form>
    </section>

    <section class="panel knowledge-panel" aria-labelledby="knowledge-manage-heading">
      <h2 id="knowledge-manage-heading">管理資料</h2>
      <div class="knowledge-picker">
        <label for="knowledge-base">選擇知識庫</label>
        <select id="knowledge-base" v-model="selectedId" aria-label="選擇知識庫" :disabled="kb.pending || !kb.bases?.length">
          <option v-if="!kb.bases?.length" :value="null">{{ kb.loading ? '正在讀取…' : kb.listError ? '無法取得知識庫' : '尚無知識庫' }}</option>
          <option v-for="base in kb.bases" :key="base.id" :value="base.id">{{ base.name }}</option>
        </select>
        <span v-if="selected">{{ selected.files.toLocaleString('zh-TW') }} 個檔案</span>
      </div>
      <div v-if="selected" class="knowledge-actions">
        <button type="button" class="button" :disabled="kb.pending" @click="importFiles(false)"><FilePlus2 aria-hidden="true" />匯入檔案</button>
        <button type="button" class="button" :disabled="kb.pending" @click="importFiles(true)"><FolderPlus aria-hidden="true" />匯入資料夾</button>
        <button type="button" class="button" :disabled="kb.pending" @click="refresh"><RefreshCw aria-hidden="true" />增量更新</button>
      </div>
      <p v-if="kb.pending" role="status">正在處理知識庫…</p>
      <p v-else-if="notice" role="status">{{ notice }}</p>
      <p v-if="kb.error" class="knowledge-warning" role="alert">{{ kb.error }}</p>
      <p v-if="kb.listError" class="knowledge-warning" role="alert">{{ kb.listError }} <button type="button" class="button" :disabled="kb.loading || kb.pending" @click="kb.load()">重新讀取</button></p>

      <div v-if="report" class="knowledge-report" role="status">
        <h3>最近處理結果</h3>
        <dl>
          <div><dt>新增</dt><dd>{{ report.added }}</dd></div>
          <div><dt>變更</dt><dd>{{ report.changed }}</dd></div>
          <div><dt>未變更</dt><dd>{{ report.unchanged }}</dd></div>
          <div><dt>移除</dt><dd>{{ report.removed }}</dd></div>
        </dl>
        <ul v-if="report.warnings.length" class="knowledge-warning"><li v-for="(warning, index) in report.warnings" :key="index">{{ warning }}</li></ul>
      </div>
    </section>
  </div>
</template>

<style scoped>
.knowledge-page { max-width: 880px; margin-inline: auto; overflow-wrap: anywhere; }
.knowledge-heading { display: flex; align-items: center; gap: 10px; }
.knowledge-heading svg { color: var(--primary); width: 23px; height: 23px; }
.knowledge-intro { margin: 3px 0 12px; }
.knowledge-panel { display: grid; grid-template-columns: minmax(0, 1fr); gap: 10px; margin-block: 10px; padding: clamp(12px, 2vw, 18px); }
.knowledge-create, .knowledge-picker, .knowledge-actions { display: flex; flex-wrap: wrap; align-items: center; gap: 7px 10px; }
.knowledge-create input, .knowledge-picker select { flex: 1 1 180px; max-width: 100%; min-width: 0; border: 1px solid #4a4660; border-radius: 7px; padding: 6px 8px; background: #151621; }
.knowledge-create input { max-width: min(100%, 440px); }
.knowledge-picker select { max-width: min(100%, 360px); text-overflow: ellipsis; }
.knowledge-picker span { color: var(--muted); font-size: 12px; }
.knowledge-page .button { font-size: 12px; padding: 5px 9px; min-height: 33px; }
.knowledge-page .button svg { width: 15px; height: 15px; }
.knowledge-report { border: 1px solid var(--border); border-radius: 9px; padding: 10px; background: #151620; }
.knowledge-report h3 { font-size: 13px; font-weight: 650; }
.knowledge-report dl { display: flex; flex-wrap: wrap; gap: 5px 22px; margin-block: 5px; }
.knowledge-report dl > div { display: flex; align-items: baseline; gap: 6px; }
.knowledge-report dt { font-size: 12px; color: var(--muted); }
.knowledge-report ul { list-style: disc; padding-inline-start: 20px; font-size: 12px; }
.knowledge-warning { color: #ffc5a5; }
</style>
