<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { useTeam, type TeamRequest } from '../../stores/team'
import { useChats } from '../../stores/chats'
import { creativeNames, useCreative } from '../../stores/creative'

const store = useTeam()
const chats = useChats()
const creative = useCreative()
const dialog = ref<HTMLDialogElement>()
const title = ref(''), goal = ref(''), model = ref(''), reviewer = ref('')
const parent = ref<number | null>(null)
const mode = ref<TeamRequest['mode']>('general')
const documents = ref<{ name: string; text: string; bytes: number }[]>([])
const inputs = ref<string[]>([])
const fileError = ref(''), readingFiles = ref(false)
let pickerGeneration = 0
const encoder = new TextEncoder()
const maxDocumentBytes = 12288
const documentHeader = (name: string) => `檔名：${name}\n`
const works = computed(() => creative.status?.jobs.filter(job => job.status === 'done') ?? [])
const formError = computed(() => encoder.encode(title.value.trim()).length > 160 ? '隊伍名稱最多 160 位元組。'
  : encoder.encode(goal.value.trim()).length > 3800 ? '任務目標最多 3,800 位元組。' : '')
const ready = computed(() => !!title.value.trim() && !!goal.value.trim() && !formError.value && !readingFiles.value && !chats.busy
  && [model.value, reviewer.value].every(path => chats.models.some(item => item.path === path)))

watch(() => store.creatorOpen, async open => {
  if (!open) { pickerGeneration++; dialog.value?.close(); return }
  title.value = ''; goal.value = ''; documents.value = []; inputs.value = []; fileError.value = ''; readingFiles.value = false
  mode.value = 'general'; parent.value = store.creatorParent
  model.value = chats.models[0]?.path ?? ''; reviewer.value = chats.models[1]?.path ?? model.value
  creative.monitor()
  await nextTick()
  if (store.creatorOpen && !dialog.value?.open) dialog.value?.showModal()
})

function close(event?: Event) {
  event?.preventDefault()
  if (!store.pending) store.creatorOpen = false
}

async function readFiles(event: Event) {
  const input = event.target as HTMLInputElement
  const files = Array.from(input.files ?? [])
  input.value = ''
  if (!files.length || readingFiles.value) return
  fileError.value = ''
  const total = documents.value.reduce((sum, file) => sum + file.bytes, 0) + files.reduce((sum, file) => sum + file.size + encoder.encode(documentHeader(file.name)).length, 0)
  if (documents.value.length + files.length > 12 || total > maxDocumentBytes || files.some(file => !/\.(txt|md|csv)$/i.test(file.name))) {
    fileError.value = '請選擇 TXT、Markdown 或 CSV，最多 12 個檔案，含檔名合計不超過 12 KiB。'
    return
  }
  const generation = ++pickerGeneration
  readingFiles.value = true
  try {
    const opened = await Promise.all(files.map(async file => ({ name: file.name, text: await file.text(), bytes: file.size + encoder.encode(documentHeader(file.name)).length })))
    if (generation !== pickerGeneration) return
    if (opened.some(file => !file.text.trim() || /[\u0000\ufffd]/.test(file.text))) {
      fileError.value = '有檔案為空白或無法辨識為 UTF-8 文字，本次未加入。'
      return
    }
    documents.value.push(...opened)
  } catch { if (generation === pickerGeneration) fileError.value = '無法讀取這次選擇的文件。' }
  finally { if (generation === pickerGeneration) readingFiles.value = false }
}

async function submit() {
  if (!ready.value || store.pending) return
  await store.create({ title: title.value.trim(), goal: goal.value.trim(), mode: mode.value, parent: parent.value,
    model: model.value, reviewer: mode.value==='story'?model.value:reviewer.value, documents: mode.value==='story'?[]:documents.value.map(file => documentHeader(file.name) + file.text),
    inputs: mode.value === 'general' ? [...inputs.value] : [],
  })
}
</script>

<template>
  <dialog ref="dialog" class="team-dialog" aria-labelledby="team-create-heading" @cancel="close">
    <form class="team-form" data-testid="team-create-dialog" @submit.prevent="submit">
      <h2 id="team-create-heading">建立 AI 團隊</h2>
      <div class="team-fields">
        <label>隊伍名稱<input v-model="title" data-testid="team-title" autofocus :disabled="store.pending" /></label>
        <label>模式<select v-model="mode" data-testid="team-mode" :disabled="store.pending"><option value="general">一般分工</option><option value="story">故事短片</option></select></label>
      </div>
      <label>任務目標<textarea v-model="goal" data-testid="team-goal" rows="4" :disabled="store.pending" /></label>
      <label>放入<select v-model="parent" data-testid="team-parent" :disabled="store.pending"><option :value="null">頂層對話</option><option v-for="node in chats.nodes" :key="node.id" :value="node.id">{{ node.kind === 'project' ? '專案' : '對話' }} · {{ node.title }}</option></select></label>
      <div class="team-fields">
        <label>規劃模型<select v-model="model" data-testid="team-model" :disabled="store.pending"><option v-if="!chats.models.length" value="">沒有已安裝的聊天模型</option><option v-for="item in chats.models" :key="item.path" :value="item.path">{{ item.name }}</option></select></label>
        <label v-if="mode==='general'">核查模型<select v-model="reviewer" data-testid="team-reviewer" :disabled="store.pending"><option v-if="!chats.models.length" value="">沒有已安裝的聊天模型</option><option v-for="item in chats.models" :key="item.path" :value="item.path">{{ item.name }}</option></select></label>
      </div>
      <p v-if="mode==='story'">設定表和分鏡先用規劃模型撰寫。請先確認人物與物件參考圖，再選定四個鏡頭，每鏡 5 秒。</p>
      <template v-else>
      <label>附加文字文件<input type="file" accept=".txt,.md,.csv" multiple data-testid="team-documents" :disabled="store.pending || readingFiles" @change="readFiles" /></label>
      <p>附件限 UTF-8 文字，最多 12 個檔案，含檔名合計 12 KiB。內容僅供團隊參考。</p>
      <p v-if="fileError" class="team-error" role="alert">{{ fileError }}</p>
      <ul v-if="documents.length" class="team-compact-list"><li v-for="(file, index) in documents" :key="index">{{ file.name }} <button type="button" class="team-link" :disabled="store.pending" @click="documents.splice(index, 1)">移除附件</button></li></ul>
      </template>
      <details v-if="mode === 'general'" class="team-disclosure">
        <summary>選用既有作品（{{ inputs.length }}）</summary>
        <p v-if="!works.length">尚無可選用的完成作品。</p>
        <div v-else class="team-input-list"><label v-for="job in works" :key="job.id" class="team-check"><input v-model="inputs" type="checkbox" :value="job.id" data-testid="team-input" :disabled="store.pending || (inputs.length >= 12 && !inputs.includes(job.id))" />{{ creativeNames[job.kind] }} · {{ job.id }} {{ job.prompt }}</label></div>
      </details>
      <p v-if="store.error" class="team-error" role="alert">{{ store.error }}</p>
      <p v-if="formError" class="team-error" role="alert">{{ formError }}</p>
      <div class="team-actions team-end"><button type="button" class="button" :disabled="store.pending" @click="close()">返回</button><button type="submit" class="button primary" data-testid="team-create-submit" :disabled="!ready || store.pending">{{ store.pending ? '正在建立…' : '建立並查看計畫' }}</button></div>
    </form>
  </dialog>
</template>
