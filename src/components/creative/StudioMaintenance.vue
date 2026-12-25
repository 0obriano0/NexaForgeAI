<script setup lang="ts">
import { computed, nextTick, ref } from 'vue'
import { creativeSize, useCreative } from '../../stores/creative'

const studio = useCreative()
const install = computed(() => studio.status?.install)
const maintenance = computed(() => studio.status?.maintenance)
const missing = computed(() => install.value?.items.filter(item => !item.present).reduce((sum, item) => sum + item.size, 0) ?? 0)
const dialog = ref<HTMLDialogElement>()
const action = ref<'install' | 'remove'>('install')
const accepted = ref(false)
const copyResult = ref('')
const dinoLicense = 'https://github.com/facebookresearch/dinov3/blob/main/LICENSE.md'

async function confirm(kind: typeof action.value) {
  if (studio.pending || maintenance.value?.active || studio.queue.length) return
  action.value = kind
  accepted.value = false
  copyResult.value = ''
  await nextTick()
  dialog.value?.showModal()
}

async function proceed() {
  if (studio.pending || maintenance.value?.active || studio.queue.length || !install.value || studio.statusError) return
  if (action.value === 'install' && (!accepted.value || !install.value.items.length)) return
  await studio.setup(action.value)
  if (!studio.error) dialog.value?.close()
}

async function copyLicense() {
  try { await navigator.clipboard.writeText(dinoLicense); copyResult.value = '已複製網址。' }
  catch { copyResult.value = '無法複製，請選取文字後手動複製。' }
}
</script>

<template>
  <section class="panel creative-panel" data-testid="studio-maintenance" aria-label="安裝與維護">
    <div class="creative-section-heading"><h2>安裝與維護</h2><span v-if="install" class="creative-badge" :data-state="install.ready ? 'done' : 'queued'">{{ install.ready ? '已就緒' : '尚未就緒' }}</span></div>
    <p>作品與共用模型會在移除創作環境後保留。完成安裝後可離線創作。</p>
    <p v-if="install?.problem" class="creative-warning">{{ install.problem }}</p>
    <dl v-if="install" class="creative-install-paths"><div><dt>創作根目錄</dt><dd>{{ install.root }}</dd></div><div v-if="install.environment"><dt>實際環境</dt><dd>{{ install.environment }}</dd></div><div v-if="install.retained"><dt>保留檔案</dt><dd>{{ install.retained }}</dd></div><div><dt>共用模型</dt><dd>{{ install.models }}</dd></div><div v-if="studio.status?.folder"><dt>作品位置</dt><dd>{{ studio.status.folder }}</dd></div></dl>
    <p v-if="install?.items.length">未就緒項目的完整檔案合計 {{ creativeSize(missing) }}，實際下載量依續傳狀態而定。</p>
    <div v-if="maintenance?.stage || maintenance?.active" class="creative-progress" role="status">
      <span>{{ maintenance.stage || '正在處理環境…' }}<template v-if="maintenance.active"> · {{ maintenance.percent }}%</template></span>
      <progress v-if="maintenance.active" max="100" :value="maintenance.percent" aria-label="環境維護進度" />
    </div>
    <p v-if="maintenance?.error" class="creative-warning" role="alert">{{ maintenance.error }}</p>
    <p v-if="studio.queue.length">創作仍在排隊或執行中，完成後可維護環境。</p>
    <div class="creative-actions">
      <button v-if="!install?.ready" type="button" data-testid="studio-install" class="button primary" :disabled="!install?.items.length || studio.pending || !!studio.queue.length || maintenance?.active || !!studio.statusError" @click="confirm('install')">檢視安裝清單</button>
      <button type="button" data-testid="studio-remove" class="button" :disabled="!install || studio.pending || !!studio.queue.length || maintenance?.active || !!studio.statusError" @click="confirm('remove')">移除創作環境</button>
      <button v-if="maintenance?.active" type="button" data-testid="studio-cancel-setup" class="button" :disabled="studio.pending" @click="studio.setup('cancel')">取消維護</button>
    </div>
    <dialog ref="dialog" class="creative-dialog" aria-labelledby="creative-setup-title" @cancel="studio.pending && $event.preventDefault()">
      <div class="creative-dialog-body">
        <h2 id="creative-setup-title">{{ action === 'install' ? '確認下載與安裝' : '確認移除創作環境' }}</h2>
        <template v-if="action === 'install'">
          <p>請核對全部來源、授權、大小與儲存位置。確認後才會下載缺少的項目。</p>
          <p>安裝需要電腦上已有的 7-Zip。</p>
          <ul class="creative-install-items" aria-label="安裝項目">
            <li v-for="item in install?.items" :key="item.id" data-testid="studio-install-item">
              <strong>{{ item.id }}</strong><span>{{ item.present ? '已存在' : '待安裝' }} · {{ creativeSize(item.size) }} · {{ item.license || '授權無法取得' }}</span>
              <span>來源 {{ item.url }}</span><span>位置 {{ item.path }}</span>
            </li>
          </ul>
          <div class="creative-license">
            <p>Meta DINOv3 可商用，須遵守用途與貿易限制，使用及散布均受授權條款約束。</p>
            <code>{{ dinoLicense }}</code>
            <button type="button" class="button" data-testid="studio-license-copy" @click="copyLicense">複製條款網址</button>
            <p v-if="copyResult" role="status">{{ copyResult }}</p>
            <label><input v-model="accepted" type="checkbox" data-testid="studio-license-consent" /> 我已閱讀並同意 Meta DINOv3 授權條款</label>
          </div>
        </template>
        <p v-else>將移除獨立創作環境。作品與共用模型會保留。</p>
        <p v-if="studio.error" class="creative-warning" role="alert">{{ studio.error }}</p>
        <div class="creative-actions creative-actions-end">
          <button type="button" class="button" autofocus :disabled="studio.pending" @click="dialog?.close()">返回</button>
          <button type="button" class="button primary" data-testid="studio-setup-confirm" :disabled="studio.pending || !install || !!studio.queue.length || maintenance?.active || !!studio.statusError || (action === 'install' && (!install.items.length || !accepted))" @click="proceed">{{ action === 'install' ? '確認安裝' : '確認移除' }}</button>
        </div>
      </div>
    </dialog>
  </section>
</template>
