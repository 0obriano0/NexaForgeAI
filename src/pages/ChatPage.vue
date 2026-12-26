<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import type { ObjectDirective } from 'vue'
import { isTauri } from '@tauri-apps/api/core'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import {
  ArrowDown, ArrowUp, ChevronDown, Cpu, MessageSquare, Paperclip, Pencil, Plus, SlidersHorizontal, Square,
} from 'lucide-vue-next'
import ExportChat from '../components/ExportChat.vue'
import MessageBody from '../components/MessageBody.vue'
import VisionAsk from '../components/VisionAsk.vue'
import TeamWorkspace from '../components/team/TeamWorkspace.vue'
import type { KnowledgeSource } from '../chats'
import { unpackQuestion, useChats } from '../stores/chats'
import { useKnowledge } from '../stores/knowledge'
import { useTeam } from '../stores/team'
import '../chat.css'

const c = useChats()
const kb = useKnowledge()
const teams = useTeam()
const teamNode = computed(() => c.currentId === null ? undefined : teams.byNode.get(c.currentId))
const transcript = ref<HTMLElement | null>(null)
const sourceDialog = ref<HTMLDialogElement>()
const activeSource = ref<KnowledgeSource>()
const composerInput = ref<HTMLTextAreaElement | null>(null)
const editVersion = ref<number>()
const following = ref(true)
const lastMessage = computed(() => c.messages.at(-1))
const canRequest = computed(() => !!c.current && !c.busy && !c.blocked)
const canSend = computed(() => canRequest.value && !!c.draft.trim() && !c.attachmentIssue && !c.attachmentReading)
const canAttach = computed(() => !teamNode.value && !!c.current && !c.busy && !c.loading && !c.forking && !c.attachmentReading && !c.restoring && !c.editing)
const canFork = computed(() => !c.busy && !c.loading && !c.forking && !c.attachmentReading && !c.editing && !c.restoring)
let active = true
let stopDrop: (()=>void) | undefined
let dropTimer: ReturnType<typeof setTimeout> | undefined

const vCollapseAfterStreaming: ObjectDirective<HTMLDetailsElement, string> = {
  beforeUpdate(details, { oldValue, value }) {
    if (oldValue === 'streaming' && value !== 'streaming') details.open = false
  },
}

const model = computed({
  get: () => c.current?.model ?? '',
  set: (path: string) => { void c.setModel(path) },
})

const inheritedModel = computed(() => {
  if (!model.value) return c.effectiveModel
  if ('inheritedModel' in c && typeof c.inheritedModel === 'string') return c.inheritedModel
  return undefined
})

function modelLabel(path: string) {
  return path ? c.modelName(path) || path : '未選擇模型'
}

const finishLabels = {
  stop: { label: '回覆完成', tone: 'complete' },
  length: { label: '已達回覆長度上限', tone: 'length' },
  cancelled: { label: '已停止生成', tone: 'stopped' },
  error: { label: '引擎發生錯誤', tone: 'error' },
} as const

function finishStatus(finish: string, error: string | null) {
  if (error || finish === 'error') return finishLabels.error
  if (finish === 'stop' || finish === 'length' || finish === 'cancelled') return finishLabels[finish]
  return undefined
}

const messages = computed(() => {
  let userId: number | undefined
  return c.messages.map(message => {
    if (message.role === 'user') userId = message.id > 0 ? message.id : undefined
    const question = message.role === 'user' ? unpackQuestion(message.content) : undefined
    return { message, userId, question, status: message.role === 'assistant' ? finishStatus(message.finish, message.error) : undefined }
  })
})

function updateFollowing() {
  const viewport = transcript.value
  if (viewport) following.value = viewport.scrollHeight - viewport.scrollTop - viewport.clientHeight <= 40
}

function jumpToLatest() {
  following.value = true
  const viewport = transcript.value
  if (viewport) viewport.scrollTop = viewport.scrollHeight
}

watch(() => c.current?.id, () => {
  sourceDialog.value?.close()
  activeSource.value = undefined
  jumpToLatest()
}, { flush: 'post' })
watch([
  () => c.messages.length,
  () => lastMessage.value?.id,
  () => lastMessage.value?.content,
  () => lastMessage.value?.reasoning,
  () => lastMessage.value?.finish,
  () => lastMessage.value?.error,
], () => {
  if (following.value) jumpToLatest()
}, { flush: 'post' })
onMounted(() => {
  jumpToLatest()
  void kb.load()
  if (!isTauri()) return
  void getCurrentWebview().onDragDropEvent(({ payload }) => {
    if (payload.type !== 'drop' || !canAttach.value || c.modal) return
    const id = c.current?.id
    clearTimeout(dropTimer)
    dropTimer = setTimeout(() => {
      if (active && canAttach.value && !c.modal && c.current?.id === id) void c.readAttachments('drop')
    }, 80)
  }).then(unlisten => {
    if (active) stopDrop = unlisten
    else unlisten()
  }).catch(() => {
    if (active) c.error = '無法啟用附件拖放，仍可使用「附加檔案」選擇檔案。'
  })
})
onBeforeUnmount(() => { active = false; clearTimeout(dropTimer); stopDrop?.() })

async function inspectSource(source: KnowledgeSource) {
  activeSource.value = source
  await nextTick()
  if (activeSource.value && sourceDialog.value && !sourceDialog.value.open) sourceDialog.value.showModal()
}

async function branch(id: number, regenerate: boolean) {
  if (!canFork.value) return
  const opened = await c.forkMessage(id, regenerate)
  if (opened && !regenerate) {
    editVersion.value = c.current?.id
    await nextTick()
    composerInput.value?.focus()
  }
}

function submit() {
  if (!canSend.value) return
  editVersion.value = undefined
  jumpToLatest()
  void c.send()
}

function continueReply() {
  if (!canRequest.value || lastMessage.value?.finish !== 'length') return
  jumpToLatest()
  void c.send(true)
}

function editChat() {
  if (c.current) void c.edit(c.current.id)
}

function toggleThinking() {
  if (c.current && c.supportsThinking === true && !c.busy) void c.setThinking(!c.current.thinking)
}

function focusLatest() {
  jumpToLatest()
  transcript.value?.focus({ preventScroll: true })
}

function onComposerKeydown(event: KeyboardEvent) {
  if (event.key !== 'Enter' || event.shiftKey || event.isComposing || event.keyCode === 229) return
  event.preventDefault()
  submit()
}
</script>

<template>
  <TeamWorkspace v-if="teamNode" :team="teamNode.team" :step-id="teamNode.step?.id" />
  <section v-else class="chat-page" aria-label="AI 對話">
    <template v-if="c.current">
      <div class="chat-heading">
        <div class="chat-heading-title">
          <MessageSquare aria-hidden="true" />
          <h1 :title="c.current.title">{{ c.current.title }}</h1>
          <button type="button" class="chat-icon-button" aria-label="編輯聊天" title="編輯聊天" :disabled="c.busy" @click="editChat">
            <Pencil aria-hidden="true" />
          </button>
        </div>
        <div class="chat-heading-tools">
          <label class="chat-model" :title="modelLabel(c.effectiveModel)">
            <Cpu aria-hidden="true" />
            <span class="sr-only">聊天模型</span>
            <select v-model="model" :disabled="c.busy">
              <option value="">{{ inheritedModel === undefined ? '沿用上層設定' : `沿用上層 · ${modelLabel(inheritedModel)}` }}</option>
              <option v-if="model && !c.models.some(item => item.path === model)" :value="model">{{ modelLabel(model) }}（無法取得）</option>
              <option v-for="item in c.models" :key="item.path" :value="item.path">{{ item.name }}</option>
            </select>
            <ChevronDown aria-hidden="true" />
          </label>
          <button type="button" class="chat-tool-button chat-preferences-button" aria-label="對話參數與提示設定" title="對話參數與提示設定" :disabled="c.busy" @click="c.preferences()">
            <SlidersHorizontal aria-hidden="true" /><span>對話設定</span>
          </button>
          <ExportChat :key="c.current.id" :id="c.current.id" :title="c.current.title" :disabled="c.busy" />
        </div>
      </div>

      <div class="chat-context" :key="c.current.id">
        <button type="button" class="chat-tool-button team-chat-entry" data-testid="team-create-from-chat" :disabled="c.busy || teams.pending" @click="teams.showCreator(c.current.id)">建立 AI 團隊</button>
        <details class="chat-prompt">
          <summary><ChevronDown aria-hidden="true" />系統提示<span v-if="c.promptSource">{{ c.promptSource }}</span></summary>
          <div class="chat-prompt-panel" tabindex="0">{{ c.effectivePrompt || '未設定系統提示' }}</div>
        </details>
        <button v-if="c.supportsThinking === true" type="button" role="switch" class="chat-thinking-switch" :aria-checked="c.current.thinking" :disabled="c.busy" @click="toggleThinking">
          <span class="chat-thinking-track" aria-hidden="true"></span>思考
        </button>
        <span v-if="c.context > 0" class="chat-token-limit">上下文 {{ c.context.toLocaleString('zh-TW') }}</span>
        <span v-if="c.limit > 0" class="chat-token-limit">回覆上限 {{ c.limit.toLocaleString('zh-TW') }}</span>
        <label class="chat-knowledge-picker">
          <span>知識庫</span>
          <select v-model="c.knowledgeId" aria-label="選擇知識庫" :disabled="c.busy || c.forking || c.loading || (kb.loading && !kb.bases)">
            <option :value="null">不使用知識庫</option>
            <option v-if="c.knowledgeId !== null && !kb.bases?.some(base => base.id === c.knowledgeId)" :value="c.knowledgeId">原選知識庫無法取得</option>
            <option v-for="base in kb.bases" :key="base.id" :value="base.id">{{ base.name }}</option>
          </select>
        </label>
        <RouterLink v-if="!kb.loading && !kb.listError && !kb.bases?.length" class="chat-knowledge-link" to="/knowledge">管理知識庫</RouterLink>
        <button v-if="kb.listError" type="button" class="chat-copy" :title="kb.listError" :disabled="kb.loading" @click="kb.load()">重讀知識庫</button>
        <p v-if="c.knowledgeId !== null" class="chat-knowledge-hint">只用本輪問題查詢所選知識庫，舊訊息不送出。找不到依據時會回答「不知道」。</p>
      </div>

      <div class="chat-transcript-area">
        <div ref="transcript" class="chat-transcript" tabindex="0" role="region" aria-label="對話紀錄" @scroll.passive="updateFollowing">
          <div v-if="!c.messages.length" class="chat-empty chat-empty-inline">
            <MessageSquare aria-hidden="true" />
            <h2>傳送第一則訊息</h2>
            <p>在下方輸入想詢問或討論的內容。</p>
          </div>
          <div v-else class="chat-messages">
            <article v-for="{ message, status, question, userId } in messages" :key="message.id" class="chat-message" :class="{ 'chat-message-user': message.role === 'user' }">
              <div class="chat-message-role">{{ message.role === 'user' ? '你' : message.role === 'assistant' ? 'AI' : '系統' }}</div>
              <details v-if="message.role === 'assistant' && message.reasoning.trim()" v-collapse-after-streaming="message.finish" class="chat-reasoning">
                <summary><ChevronDown aria-hidden="true" />{{ message.finish === 'streaming' && !message.content.trim() ? '思考中' : '查看思考' }}</summary>
                <div class="chat-reasoning-body">{{ message.reasoning }}</div>
              </details>
              <MessageBody v-if="(question?.text ?? message.content).trim()" :content="question?.text ?? message.content" :plain="message.role === 'user'" />
              <div v-if="message.role === 'assistant' && message.sources?.length" class="chat-sources">
                <strong>知識庫來源</strong>
                <ul><li v-for="(source, index) in message.sources" :key="index">
                  <button type="button" class="chat-tool-button" :aria-label="`查看來源 ${source.path} 第 ${source.line} 行`" @click="inspectSource(source)">{{ source.path }} · 第 {{ source.line }} 行</button>
                </li></ul>
              </div>
              <details v-if="question?.files.length" class="chat-sent-files">
                <summary>已送出的附件（{{ question.files.length }}）</summary>
                <div v-for="(file, index) in question.files" :key="index"><strong>{{ file.name }}</strong><p>{{ file.notice }}</p><p class="chat-file-preview">{{ file.text }}</p></div>
              </details>
              <div v-if="status" class="chat-finish" :data-tone="status.tone">
                <span>{{ status.label }}</span>
                <span v-if="message.error" class="chat-finish-detail">{{ message.error }}</span>
                <span v-if="status.tone === 'length' && message.reasoning.trim() && !message.content.trim()" class="chat-finish-detail">思考已用完回覆長度，尚未開始回答</span>
                <span v-if="status.tone === 'length' && message.id === lastMessage?.id && message.sources?.length && c.knowledgeId === null" class="chat-finish-detail">重新開啟程式後，請重新選擇原回覆使用的知識庫再繼續。</span>
                <button v-if="status.tone === 'length' && message.id === lastMessage?.id" type="button" class="chat-tool-button" :disabled="!canRequest" @click="continueReply">繼續</button>
              </div>
              <div v-if="userId && (message.role === 'user' || message.role === 'assistant')" class="chat-turn-actions">
                <button v-if="message.role === 'user'" type="button" class="chat-copy" :disabled="!canFork" @click="branch(userId, false)">編輯訊息</button>
                <button v-else type="button" class="chat-copy" :disabled="!canFork || !!c.blocked" @click="branch(userId, true)">重新生成</button>
              </div>
            </article>
          </div>
        </div>
        <button v-if="!following && c.messages.length" type="button" class="chat-tool-button chat-jump" @click="focusLatest"><ArrowDown aria-hidden="true" />最新訊息</button>
      </div>

      <form class="chat-composer" @submit.prevent="submit">
        <div v-if="c.phase || c.busy || c.error || c.blocked || c.estimate || c.attachmentIssue || editVersion === c.current.id" class="chat-composer-status">
          <p v-if="c.phase || c.busy" class="chat-phase" role="status">{{ c.phase || '正在生成回覆…' }}</p>
          <p v-if="c.error" class="chat-problem" role="alert">{{ c.error }}</p>
          <p v-if="c.blocked && c.blocked !== c.error" class="chat-problem" role="status">{{ c.blocked }}</p>
          <p v-if="c.attachmentIssue" class="chat-problem" role="status">{{ c.attachmentIssue }}</p>
          <p v-if="editVersion === c.current.id" class="chat-phase" role="status">已建立新對話版本，可修改後送出。原對話仍可從側欄開啟。</p>
          <p v-if="c.estimate" class="chat-estimate">{{ c.estimate }}</p>
        </div>
        <details v-if="c.attachments.length" class="chat-draft-files" open>
          <summary>附件（{{ c.attachments.length }}），共選取 {{ c.attachments.reduce((total, file) => total + file.length, 0) }} 字</summary>
          <div class="chat-file-list">
            <div v-for="(file, index) in c.attachments" :key="index" class="chat-file-item">
              <div class="chat-file-title"><strong>{{ file.name }}</strong><button type="button" class="chat-copy" :disabled="c.busy" @click="c.attachments.splice(index, 1)">移除附件</button></div>
              <p>{{ file.notice }}（原文 {{ file.total }} 字）</p>
              <template v-if="file.text.length">
                <div class="chat-file-range">
                  <label>原文起始字 <input type="number" :min="file.offset + 1" :max="file.offset + Array.from(file.text).length" :value="file.offset + file.start + 1" :disabled="c.busy" @change="c.setAttachmentStart(index, Number(($event.target as HTMLInputElement).value))" /></label>
                  <label>送出字數 <input type="number" min="0" :max="Array.from(file.text).length - file.start" :value="file.length" :disabled="c.busy" @change="c.setAttachmentLength(index, Number(($event.target as HTMLInputElement).value))" /></label>
                </div>
                <p v-if="file.length">將送出原文第 {{ file.offset + file.start + 1 }} 至 {{ file.offset + file.start + file.length }} 字。</p>
                <details v-if="file.length"><summary>預覽送出內容</summary><p class="chat-file-preview">{{ Array.from(file.text).slice(file.start, file.start + file.length).join('') }}</p></details>
                <p v-else>本檔未選取文字，送出時會略過。</p>
              </template>
              <p v-else>無可送出的文字。</p>
            </div>
          </div>
        </details>
        <div class="chat-compose-box">
          <button type="button" class="chat-icon-button" aria-label="附加檔案" title="附加檔案或將檔案拖到對話" :disabled="!canAttach" @click="c.readAttachments('pick')"><Paperclip aria-hidden="true" /></button>
          <VisionAsk />
          <textarea ref="composerInput" v-model="c.draft" rows="2" aria-label="輸入訊息" placeholder="輸入訊息…" aria-describedby="chat-keyboard-hint" @keydown="onComposerKeydown"></textarea>
          <button v-if="c.busy" type="button" class="chat-send chat-stop" @click="c.cancel()"><Square aria-hidden="true" /><span>停止</span></button>
          <button v-else type="submit" class="chat-send" aria-label="送出訊息" title="送出訊息" :disabled="!canSend"><ArrowUp aria-hidden="true" /><span>送出</span></button>
        </div>
        <p v-if="c.attachmentReading" class="chat-keyboard-hint" role="status">正在讀取附件…</p>
        <p id="chat-keyboard-hint" class="chat-keyboard-hint">可拖放檔案 · Enter 送出 · Shift+Enter 換行</p>
      </form>
    </template>

    <div v-else class="chat-empty chat-empty-page">
      <MessageSquare aria-hidden="true" />
      <h1>AI 對話</h1>
      <p>從側欄選擇一段對話，或建立新對話。</p>
      <button type="button" class="chat-send" :disabled="c.busy" @click="c.newChat(null)"><Plus aria-hidden="true" />新增對話</button>
      <button type="button" class="chat-tool-button" data-testid="team-create-from-chat" :disabled="c.busy || teams.pending" @click="teams.showCreator()">建立 AI 團隊</button>
      <p v-if="c.error" class="chat-problem" role="alert">{{ c.error }}</p>
    </div>
    <dialog ref="sourceDialog" class="chat-source-dialog" aria-labelledby="chat-source-title">
      <div v-if="activeSource" class="chat-source-content">
        <h2 id="chat-source-title">引用原文</h2>
        <p>{{ activeSource.path }} · 起始第 {{ activeSource.line }} 行</p>
        <pre tabindex="0" aria-label="來源原文">{{ activeSource.text }}</pre>
        <button type="button" class="chat-tool-button" autofocus @click="sourceDialog?.close()">關閉</button>
      </div>
    </dialog>
  </section>
</template>

<style scoped>
.chat-turn-actions { display:flex; flex-wrap:wrap; margin-top:4px; }
.chat-sent-files, .chat-draft-files { margin-top:5px; padding:4px 8px; border:1px solid var(--border); border-radius:7px; font-size:12px; overflow-wrap:anywhere; }
.chat-draft-files { margin:0 0 5px; background:#1c1b27; }
.chat-draft-files summary, .chat-sent-files summary { cursor:pointer; color:#d8cfff; }
.chat-file-list { max-height:clamp(48px, 16vh, 128px); overflow:auto; }
.chat-file-item { margin-block:5px; padding-top:4px; border-top:1px solid var(--border); }
.chat-file-title, .chat-file-range { display:flex; align-items:center; flex-wrap:wrap; gap:4px 10px; }
.chat-file-range input { width:6ch; padding:2px; border:1px solid var(--border); border-radius:4px; }
.chat-file-preview { max-height:120px; overflow:auto; white-space:pre-wrap; }
.chat-knowledge-picker { display:inline-flex; align-items:center; gap:5px; min-width:0; }
.chat-knowledge-picker select { max-width:min(160px, 44cqi); min-width:0; padding:2px 5px; background:#222132; color:#eee9f8; border:1px solid var(--border); border-radius:5px; text-overflow:ellipsis; }
.chat-knowledge-link { color:var(--primary); }
.chat-knowledge-hint { flex-basis:100%; font-size:11px; color:#b9b0cc; }
.chat-sources { display:grid; gap:5px; margin-block:7px; font-size:12px; color:#cdc3ee; }
.chat-sources ul { display:flex; flex-wrap:wrap; gap:4px; min-width:0; }
.chat-sources li { min-width:0; max-width:100%; }
.chat-sources button { min-height:26px; max-width:100%; padding:3px 6px; white-space:normal; overflow-wrap:anywhere; text-align:start; }
.chat-source-dialog { width:min(560px, calc(100% - 26px)); max-height:calc(100% - 26px); margin:auto; padding:0; overflow:auto; border:1px solid #524967; border-radius:12px; background:#1b1b28; color:#efebf8; }
.chat-source-dialog::backdrop { background:#0b0a13bf; }
.chat-source-content { display:grid; gap:9px; padding:14px; overflow-wrap:anywhere; }
.chat-source-content pre { max-height:min(50vh, 315px); overflow:auto; padding:8px; border:1px solid var(--border); border-radius:6px; background:#151620; white-space:pre-wrap; overflow-wrap:anywhere; }
.chat-source-content button { justify-self:end; }
</style>
