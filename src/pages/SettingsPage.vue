<script setup lang="ts">
import BackupPanel from '../components/BackupPanel.vue'
import { computed, nextTick, onMounted, ref, watch } from 'vue'
import { useChats } from '../stores/chats'
import { useRoute } from 'vue-router'
import { Activity, FolderOpen, Save, Check, HardDrive } from 'lucide-vue-next'
import { useStudioStore } from '../stores/studio'
import { chooseFolder, defaultModelDir, type Settings } from '../api'

const chats=useChats()
const storage = useRoute().path === '/storage'
const store = useStudioStore()
const draft = ref<Settings>()
const saved = ref(false)
const defaultDir = ref('')
const picking = ref(false)
const folderError = ref('')
const feedback = ref<HTMLElement>()
const busy = computed(() => store.saving || picking.value)
onMounted(async () => {
  try { defaultDir.value = await defaultModelDir() }
  catch { folderError.value = '無法取得預設位置，請自行選擇資料夾。' }
})
function edited() {
  saved.value = false
  folderError.value = ''
  if (store.settings) store.settingsError = ''
}
function setFolder(key: 'modelDir' | 'cacheDir', path: string) {
  if (!draft.value) return
  edited()
  draft.value[key] = path
}
async function browse(key: 'modelDir' | 'cacheDir') {
  if (!draft.value || busy.value) return
  picking.value = true
  try {
    const path = await chooseFolder(draft.value[key])
    if (path !== null) setFolder(key, path)
  } catch (error) {
    folderError.value = typeof error === 'string' ? error : '無法開啟資料夾選擇視窗。'
  } finally {
    picking.value = false
  }
}
watch(() => store.settings, s => {
  if (!s) return
  if (draft.value) draft.value.collapsed = s.collapsed
  else draft.value = { ...s }
}, { immediate: true })
const dirty = computed(() => !!draft.value && (['interval','cacheDir','modelDir'] as const)
  .some(k => draft.value?.[k] !== store.settings?.[k]))
function reset() {
  if (store.settings) draft.value = { ...store.settings }
  edited()
}
async function submit() {
  if (!draft.value || !dirty.value || busy.value) return
  folderError.value = ''
  saved.value = await store.save({ ...draft.value })
  await nextTick()
  feedback.value?.scrollIntoView({ block: 'nearest' })
}
const fields = [{key:'modelDir',label:'模型資料夾'}, {key:'cacheDir',label:'快取資料夾'}] as const
</script>

<template>
  <h1>{{ storage ? '儲存位置' : '一般設定' }}</h1>
  <p class="intro">設定只保存在這台電腦。</p>
  <div v-if="store.settingsError && !draft" class="alert" role="alert">
    {{ store.settingsError }} <button @click="store.reloadSettings()">重試</button>
  </div>
  <section v-if="!storage" class="panel section row"><div><h3>對話設定</h3><p>預設模型、語言提示、上下文、回覆上限與記憶體分配</p></div><button class="button" :disabled="chats.busy" @click="chats.preferences()">對話設定</button></section>
  <BackupPanel v-if="!storage"/>
  <form v-if="draft" @submit.prevent="submit" @input="edited">
    <section v-if="!storage" class="panel section">
      <h2><Activity/>硬體監控</h2>
      <div class="row">
        <div><h3>更新間隔</h3><p>間隔愈短，畫面更新愈頻繁。</p></div>
        <div class="segment" aria-label="更新間隔" role="group">
          <button v-for="n in ([1,2,5] as const)" :key="n" type="button" :aria-pressed="draft.interval === n"
            :disabled="busy" @click="draft.interval = n; saved = false">{{ n }} 秒</button>
        </div>
      </div>
    </section>
    <section v-else class="panel section">
      <h2><HardDrive/>模型與快取</h2>
      <p>選擇資料夾或輸入本機完整路徑。儲存時不會建立資料夾或搬移檔案。</p>
      <div v-for="field in fields" :key="field.key" class="folder-field">
        <label :for="field.key">{{ field.label }}</label>
        <div class="folder-row">
          <span class="path"><FolderOpen/><input :id="field.key" v-model.trim="draft[field.key]"
            :disabled="busy" type="text" spellcheck="false" placeholder="尚未指定" /></span>
          <button type="button" class="button" :aria-label="'選擇' + field.label" :disabled="busy"
            @click="browse(field.key)">選擇資料夾</button>
        </div>
        <div v-if="field.key === 'modelDir' && defaultDir" class="default-dir">
          <span>預設位置 <bdi>{{ defaultDir }}</bdi></span>
          <button v-if="draft.modelDir !== defaultDir" type="button" :disabled="busy"
            @click="setFolder('modelDir', defaultDir)">套用預設位置</button>
        </div>
      </div>
    </section>
    <div v-if="folderError || store.settingsError" ref="feedback" role="alert" class="alert">{{ folderError || store.settingsError }}</div>
    <div class="actions">
      <span v-if="saved && !dirty && !folderError && !store.settingsError" role="status"><Check/>設定已儲存</span>
      <button type="button" class="button" :disabled="!dirty || busy" @click="reset">還原變更</button>
      <button class="button primary" :disabled="!dirty || busy" type="submit"><Save/>{{ store.saving ? '儲存中…' : '儲存設定' }}</button>
    </div>
  </form>
  <p v-else-if="!store.settingsError">正在讀取設定…</p>
</template>
