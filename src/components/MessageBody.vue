<script lang="ts">
import MarkdownIt from 'markdown-it'

const markdown = new MarkdownIt({ html: false, linkify: false, breaks: true })
const escape = markdown.utils.escapeHtml
const rules = markdown.renderer.rules

type MessageRender = { chatCopyCode: string[] }

// Model output can describe a link or an image, but must never load or navigate to it.
rules.link_open = () => '<span class="chat-markdown-link">'
rules.link_close = () => '</span>'
rules.image = (tokens, index) => {
  const alt = tokens[index]?.content
  return alt ? `<span class="chat-markdown-link">${escape(alt)}</span>` : ''
}

const renderCode: NonNullable<typeof rules.fence> = (tokens, index, _options, env) => {
  const token = tokens[index]!
  const language = token.info.trim().split(/\s+/, 1)[0] || '程式碼'
  const code = env?.chatCopyCode
  const copyButton = Array.isArray(code)
    ? `<button type="button" class="chat-copy" data-copy-code="${code.push(token.content) - 1}">複製程式碼</button>`
    : ''
  return `<figure class="chat-code">
    <div class="chat-code-bar"><span>${escape(language)}</span>${copyButton}</div>
    <pre tabindex="0"><code>${escape(token.content)}</code></pre>
  </figure>\n`
}

rules.fence = renderCode
rules.code_block = renderCode
rules.paragraph_open = (tokens, index) => tokens[index]?.hidden ? '' : '<div class="chat-paragraph"><p>'
rules.paragraph_close = (tokens, index) => tokens[index]?.hidden ? '' : (
  '</p><button type="button" class="chat-copy chat-copy-paragraph" data-copy-paragraph aria-label="複製段落">複製</button></div>\n'
)
</script>

<script setup lang="ts">
import { computed, ref, watch } from 'vue'

const props = defineProps<{ content: string; plain?: boolean }>()
const copyStatus = ref('')
let copyAttempt = 0
const copyLabel = computed(() => props.plain ? '訊息' : '回答')

const rendered = computed(() => {
  const env: MessageRender = { chatCopyCode: [] }
  return { html: props.plain ? '' : markdown.render(props.content, env), code: env.chatCopyCode }
})

watch(() => props.content, () => {
  copyAttempt++
  copyStatus.value = ''
})

async function copy(text: string, label: string) {
  const attempt = ++copyAttempt
  copyStatus.value = ''
  try {
    await navigator.clipboard.writeText(text)
    if (attempt === copyAttempt) copyStatus.value = `已複製${label}`
  } catch {
    if (attempt === copyAttempt) copyStatus.value = '無法複製，請選取文字後手動複製。'
  }
}

function copyPart(event: MouseEvent) {
  if (!(event.target instanceof Element)) return
  const button = event.target.closest<HTMLButtonElement>('button[data-copy-code], button[data-copy-paragraph]')
  if (!button) return

  if ('copyCode' in button.dataset) {
    const code = rendered.value.code[Number(button.dataset.copyCode)]
    if (code !== undefined) void copy(code, '程式碼')
  } else if (button.previousElementSibling instanceof HTMLElement) {
    void copy(button.previousElementSibling.innerText, '段落')
  }
}
</script>

<template>
  <div class="chat-message-body">
    <div v-if="plain" class="chat-plain">{{ content }}</div>
    <div v-else class="chat-markdown" @click="copyPart" v-html="rendered.html"></div>
    <div class="chat-copy-row">
      <button type="button" class="chat-copy" @click="copy(content, copyLabel)">複製{{ copyLabel }}</button>
      <span role="status">{{ copyStatus }}</span>
    </div>
  </div>
</template>
