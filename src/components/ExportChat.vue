<script setup lang="ts">
import { ref, useId } from 'vue'
import { Download } from 'lucide-vue-next'
import { invoke, isTauri } from '@tauri-apps/api/core'

const props = defineProps<{ id: number; title: string; disabled?: boolean }>()
const dialog = ref<HTMLDialogElement | null>(null)
const headingId = useId()
const includeThinking = ref(false)
const exporting = ref(false)
const result = ref<
  { kind: 'success'; path: string } | { kind: 'cancelled' } | { kind: 'error'; message: string }
>()

function open() {
  const modal = dialog.value
  if (!modal || modal.open || props.disabled) return

  includeThinking.value = false
  result.value = undefined
  modal.showModal()
}

function close() {
  if (!exporting.value) dialog.value?.close()
}

function onCancel(event: Event) {
  if (exporting.value) event.preventDefault()
}

async function exportChat() {
  if (exporting.value || result.value?.kind === 'success') return

  exporting.value = true
  result.value = undefined
  try {
    if (!isTauri()) throw new Error('請在桌面應用程式中匯出。')
    const path = await invoke<string | null>('chat_export', {
      id: props.id,
      includeThinking: includeThinking.value,
    })
    result.value = path === null ? { kind: 'cancelled' } : { kind: 'success', path }
  } catch (error) {
    const message = error instanceof Error ? error.message : error
    result.value = {
      kind: 'error',
      message: typeof message === 'string' && message.trim() ? message : '請再試一次。',
    }
  } finally {
    exporting.value = false
  }
}
</script>

<template>
  <button type="button" class="chat-tool-button" aria-haspopup="dialog" title="匯出為 Markdown" :disabled="disabled" @click="open">
    <Download aria-hidden="true" /><span>匯出</span>
  </button>

  <dialog ref="dialog" class="chat-export-dialog" :aria-labelledby="headingId" @cancel="onCancel">
    <form class="chat-export-form" @submit.prevent="exportChat">
      <h2 :id="headingId">匯出為 Markdown</h2>
      <p class="chat-export-title">{{ title }}</p>

      <label v-if="result?.kind !== 'success'" class="chat-export-option">
        <input v-model="includeThinking" type="checkbox" :disabled="exporting" />
        一併匯出思考內容
      </label>

      <div class="chat-export-result" role="status" :data-kind="result?.kind">
        <template v-if="result?.kind === 'success'">
          <p>已匯出 Markdown</p>
          <p>{{ result.path }}</p>
        </template>
        <p v-else-if="result?.kind === 'cancelled'">已取消匯出。</p>
        <p v-else-if="result?.kind === 'error'">匯出失敗。{{ result.message }}</p>
        <p v-else-if="exporting">正在匯出…</p>
      </div>

      <div class="chat-export-actions">
        <button type="button" class="chat-tool-button" :disabled="exporting" @click="close">{{ result?.kind === 'success' ? '關閉' : '取消' }}</button>
        <button v-if="result?.kind !== 'success'" type="submit" class="chat-send" :disabled="exporting">選擇儲存位置</button>
      </div>
    </form>
  </dialog>
</template>
