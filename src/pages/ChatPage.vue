<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import type { ObjectDirective } from 'vue'
import {
  ArrowDown, ArrowUp, ChevronDown, Cpu, MessageSquare, Pencil, Plus, SlidersHorizontal, Square,
} from 'lucide-vue-next'
import ExportChat from '../components/ExportChat.vue'
import MessageBody from '../components/MessageBody.vue'
import { useChats } from '../stores/chats'
import '../chat.css'

const c = useChats()
const transcript = ref<HTMLElement | null>(null)
const following = ref(true)
const lastMessage = computed(() => c.messages.at(-1))
const canRequest = computed(() => !!c.current && !c.busy && !c.blocked)
const canSend = computed(() => canRequest.value && !!c.draft.trim())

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

const messages = computed(() => c.messages.map(message => ({
  message,
  status: message.role === 'assistant' ? finishStatus(message.finish, message.error) : undefined,
})))

function updateFollowing() {
  const viewport = transcript.value
  if (viewport) following.value = viewport.scrollHeight - viewport.scrollTop - viewport.clientHeight <= 40
}

function jumpToLatest() {
  following.value = true
  const viewport = transcript.value
  if (viewport) viewport.scrollTop = viewport.scrollHeight
}

watch(() => c.current?.id, jumpToLatest, { flush: 'post' })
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
onMounted(jumpToLatest)

function submit() {
  if (!canSend.value) return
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
  <section class="chat-page" aria-label="AI 對話">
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
        <details class="chat-prompt">
          <summary><ChevronDown aria-hidden="true" />系統提示<span v-if="c.promptSource">{{ c.promptSource }}</span></summary>
          <div class="chat-prompt-panel" tabindex="0">{{ c.effectivePrompt || '未設定系統提示' }}</div>
        </details>
        <button v-if="c.supportsThinking === true" type="button" role="switch" class="chat-thinking-switch" :aria-checked="c.current.thinking" :disabled="c.busy" @click="toggleThinking">
          <span class="chat-thinking-track" aria-hidden="true"></span>思考
        </button>
        <span v-if="c.context > 0" class="chat-token-limit">上下文 {{ c.context.toLocaleString('zh-TW') }}</span>
        <span v-if="c.limit > 0" class="chat-token-limit">回覆上限 {{ c.limit.toLocaleString('zh-TW') }}</span>
      </div>

      <div class="chat-transcript-area">
        <div ref="transcript" class="chat-transcript" tabindex="0" role="region" aria-label="對話紀錄" @scroll.passive="updateFollowing">
          <div v-if="!c.messages.length" class="chat-empty chat-empty-inline">
            <MessageSquare aria-hidden="true" />
            <h2>傳送第一則訊息</h2>
            <p>在下方輸入想詢問或討論的內容。</p>
          </div>
          <div v-else class="chat-messages">
            <article v-for="{ message, status } in messages" :key="message.id" class="chat-message" :class="{ 'chat-message-user': message.role === 'user' }">
              <div class="chat-message-role">{{ message.role === 'user' ? '你' : message.role === 'assistant' ? 'AI' : '系統' }}</div>
              <details v-if="message.role === 'assistant' && message.reasoning.trim()" v-collapse-after-streaming="message.finish" class="chat-reasoning">
                <summary><ChevronDown aria-hidden="true" />{{ message.finish === 'streaming' && !message.content.trim() ? '思考中' : '查看思考' }}</summary>
                <div class="chat-reasoning-body">{{ message.reasoning }}</div>
              </details>
              <MessageBody v-if="message.content.trim()" :content="message.content" :plain="message.role === 'user'" />
              <div v-if="status" class="chat-finish" :data-tone="status.tone">
                <span>{{ status.label }}</span>
                <span v-if="message.error" class="chat-finish-detail">{{ message.error }}</span>
                <span v-if="status.tone === 'length' && message.reasoning.trim() && !message.content.trim()" class="chat-finish-detail">思考已用完回覆長度，尚未開始回答</span>
                <button v-if="status.tone === 'length' && message.id === lastMessage?.id" type="button" class="chat-tool-button" :disabled="!canRequest" @click="continueReply">繼續</button>
              </div>
            </article>
          </div>
        </div>
        <button v-if="!following && c.messages.length" type="button" class="chat-tool-button chat-jump" @click="focusLatest"><ArrowDown aria-hidden="true" />最新訊息</button>
      </div>

      <form class="chat-composer" @submit.prevent="submit">
        <div v-if="c.phase || c.busy || c.error || c.blocked || c.estimate" class="chat-composer-status">
          <p v-if="c.phase || c.busy" class="chat-phase" role="status">{{ c.phase || '正在生成回覆…' }}</p>
          <p v-if="c.error" class="chat-problem" role="alert">{{ c.error }}</p>
          <p v-if="c.blocked && c.blocked !== c.error" class="chat-problem" role="status">{{ c.blocked }}</p>
          <p v-if="c.estimate" class="chat-estimate">{{ c.estimate }}</p>
        </div>
        <div class="chat-compose-box">
          <textarea v-model="c.draft" rows="2" aria-label="輸入訊息" placeholder="輸入訊息…" aria-describedby="chat-keyboard-hint" @keydown="onComposerKeydown"></textarea>
          <button v-if="c.busy" type="button" class="chat-send chat-stop" @click="c.cancel()"><Square aria-hidden="true" /><span>停止</span></button>
          <button v-else type="submit" class="chat-send" aria-label="送出訊息" title="送出訊息" :disabled="!canSend"><ArrowUp aria-hidden="true" /><span>送出</span></button>
        </div>
        <p id="chat-keyboard-hint" class="chat-keyboard-hint">Enter 送出 · Shift+Enter 換行</p>
      </form>
    </template>

    <div v-else class="chat-empty chat-empty-page">
      <MessageSquare aria-hidden="true" />
      <h1>AI 對話</h1>
      <p>從側欄選擇一段對話，或建立新對話。</p>
      <button type="button" class="chat-send" :disabled="c.busy" @click="c.newChat(null)"><Plus aria-hidden="true" />新增對話</button>
      <p v-if="c.error" class="chat-problem" role="alert">{{ c.error }}</p>
    </div>
  </section>
</template>
