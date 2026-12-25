<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { creativeError, creativeMediaType, type CreativeJob, useCreative } from '../../stores/creative'
import MeshView from './MeshView.vue'

const props = defineProps<{ job: CreativeJob }>()
const studio = useCreative()
const url = ref('')
const loading = ref(false)
const error = ref('')
const type = computed(() => creativeMediaType(props.job.ext))

function release() {
  if (url.value) URL.revokeObjectURL(url.value)
  url.value = ''
}

watch([() => props.job.id, () => props.job.status, type], async ([id, status, mime], _, onCleanup) => {
  let current = true
  onCleanup(() => { current = false })
  release()
  error.value = ''
  loading.value = false
  if (status !== 'done') return
  if (!mime) { error.value = '這個格式無法在工作室預覽，可匯出後檢視。'; return }
  loading.value = true
  try {
    const bytes = await studio.media(id)
    if (current) url.value = URL.createObjectURL(new Blob([bytes], { type: mime }))
  } catch (cause) {
    if (current) error.value = creativeError(cause, '無法載入作品預覽。')
  } finally {
    if (current) loading.value = false
  }
}, { immediate: true })
onBeforeUnmount(release)
</script>

<template>
  <div class="creative-preview" data-testid="studio-preview">
    <p v-if="error" role="alert">{{ error }}</p>
    <p v-else-if="loading" role="status">正在讀取作品…</p>
    <template v-else-if="url">
      <div v-if="type === 'model/gltf-binary'" class="creative-mesh"><MeshView :src="url" /></div>
      <video v-else-if="type.startsWith('video/')" :src="url" controls playsinline preload="metadata" aria-label="影片預覽" @error="error = '無法播放作品，可匯出後檢視。'" />
      <img v-else :src="url" alt="作品預覽" @error="error = '無法顯示圖片，可匯出後檢視。'" />
    </template>
  </div>
</template>
