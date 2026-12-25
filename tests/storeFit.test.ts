import { describe, expect, it } from 'vitest'
import type { Snapshot } from '../src/api'
import type { Offer } from '../src/api/store'
import { fit, recommend } from '../src/storeFit'

const GiB = 1024 ** 3
const model: Offer = {
  repo: 'test/model', revision: 'test', title: '測試模型', quant: 'Q4_K_M',
  parts: [{ name: 'model.gguf', bytes: 8 * GiB, sha256: '' }],
  license: '', commercial: 'unknown', publisherKind: 'conversion', updated: null, downloads: null,
  architecture: 'test', support: 'supported', blocked: null, description: '', layers: 32,
  moe: false, lazyBytes: 0, key: 'test', sizeBytes: 8 * GiB, installed: null, destination: 'e:/Models',
}
const hardware: Snapshot = {
  cpuName: null, cores: null, threads: null, cpuUsage: null,
  gpuName: null, gpuUsage: null, gpuTemp: null, vramTotal: 16, vramFree: 16,
  ramTotal: 32, ramFree: 24, os: null, cuda: true, vulkan: null,
  disks: [{ drive: 'C:\\', total: 128, free: 120 }, { drive: 'E:\\', total: 32, free: 8 }],
}
const available: Snapshot = { ...hardware, disks: [{ drive: 'E:\\', total: 32, free: 24 }] }

describe('模型商店相容性', () => {
  it('使用目的磁碟而非其他磁碟，保留安全餘量，缺額以 bytes 回傳', () => {
    expect(fit(model, hardware)).toMatchObject({ label: '順暢', reason: expect.stringContaining('儲存磁碟目前可用空間不足'), shortfall: GiB })
    const tiny = { ...hardware, disks: [{ drive: 'E:\\', total: 7, free: 4 }] }
    expect(fit(model, tiny)).toMatchObject({ label: '不建議', reason: expect.stringContaining('總容量'), shortfall: 2 * GiB })
    expect(fit({ ...model, destination: 'D:\\Models' }, available).label).toBe('未確認')
  })

  it('已安裝版本免檢查磁碟，仍檢查 CUDA 和引擎支援', () => {
    const installed = { ...model, installed: 'E:\\Models\\model.gguf' }
    const noDisks = { ...hardware, disks: [] }
    expect(fit(installed, noDisks).label).toBe('順暢')
    expect(fit(installed, { ...noDisks, cuda: false }).reason).toContain('CUDA')
    expect(fit({ ...installed, support: 'unsupported' }, null).label).toBe('不建議')
    expect(fit({ ...installed, blocked: '缺少模型分片。' }, null).reason).toBe('缺少模型分片。')
  })

  it('缺少支援資訊、硬體或層數時保留未確認狀態', () => {
    const unknownSupport = { ...model, support: 'unknown' }
    expect(fit(unknownSupport, available).reason).toContain('引擎支援未確認')
    expect(fit(unknownSupport, hardware).reason).toContain('儲存磁碟目前可用')
    expect(fit(model, null).label).toBe('未確認')
    expect(fit(model, { ...available, vramTotal: null }).label).toBe('未確認')
    expect(fit(model, { ...available, vramFree: null })).toMatchObject({
      label: '順暢', reason: expect.stringContaining('無法確認目前可用'),
    })
    expect(fit({ ...model, layers: null }, { ...available, vramTotal: 8, vramFree: 8 }).label).toBe('未確認')
  })

  it('區分混合載入、顯示記憶體暫時不足與系統記憶體總量不足', () => {
    const mixed = { ...available, vramFree: 8 }
    expect(fit(model, { ...mixed, ramFree: 1 })).toMatchObject({
      label: '順暢', reason: expect.stringContaining('關閉其他程式後可順暢執行'), shortfall: 0,
    })
    expect(fit(model, { ...mixed, vramTotal: 3, vramFree: 3 })).toMatchObject({
      label: '不建議', reason: expect.stringContaining('顯示記憶體總容量'),
    })
    const split = { ...mixed, vramTotal: 8 }
    expect(fit(model, { ...split, ramFree: 4, ramTotal: 4 })).toMatchObject({
      label: '不建議', reason: expect.stringContaining('系統記憶體總容量'),
    })
    expect(fit(model, { ...split, ramFree: 4 })).toMatchObject({
      label: '可以跑但較慢', reason: expect.stringContaining('目前可用的系統記憶體不足'),
    })
  })

  it('估算 MoE 專家分載與按需讀取的系統記憶體餘量', () => {
    const moe = { ...model, moe: true, sizeBytes: 24 * GiB, lazyBytes: 4 * GiB }
    const mixed = { ...available, vramTotal: 12, vramFree: 12, disks: [{ drive: 'E:\\', total: 64, free: 48 }] }
    expect(fit(moe, mixed)).toMatchObject({ label: '可以跑但較慢', reason: expect.stringContaining('MoE') })
    expect(fit(moe, { ...mixed, ramFree: 12 })).toMatchObject({
      label: '可以跑但較慢', reason: expect.stringContaining('目前可用的系統記憶體不足'),
    })
    expect(fit(moe, { ...mixed, vramFree: 4 }).reason).toContain('目前可用的顯示記憶體不足')
  })
})

describe('推薦同模型的量化版本', () => {
  const q8 = { ...model, quant: 'Q8_0', sizeBytes: 13 * GiB }
  const q5 = { ...model, quant: 'Q5_K_M', sizeBytes: 9 * GiB }
  const q2 = { ...model, quant: 'IQ2_XS', sizeBytes: 4 * GiB }

  it('先選順暢版本，再選同級中品質較高的量化', () => {
    const offers = [q8, q2, model, q5]
    expect(recommend(offers, available)).toBe(q5)
    expect(offers).toEqual([q8, q2, model, q5])
    expect(recommend(offers, { ...available, vramFree: 10 })).toBe(q5)
  })

  it.each([9.7, 8, 7, null])('VRAM 可用量 %s GiB 時，Q4 推薦維持一致', vramFree => {
    const q4 = { ...model, sizeBytes: 5.4 * GiB }
    const q3 = { ...model, quant: 'Q3_K_S', sizeBytes: 3.8 * GiB }
    const q2k = { ...model, quant: 'Q2_K', sizeBytes: 2.8 * GiB }
    for (const ramFree of [24, 2, null]) {
      for (const free of [24, 5, 0]) {
        const hw = { ...available, vramTotal: 12, vramFree, ramFree, disks: [{ drive: 'E:', total: 32, free }] }
        expect(recommend([q2k, q3, q4], hw)).toBe(q4)
      }
    }
  })

  it.each([
    { repo: 'Qwen/Qwen3-8B-GGUF', q4Bytes: 5027783488, q6Bytes: 6725899040, q8Bytes: 8709518112 },
    { repo: 'unsloth/Qwen3.5-9B-GGUF', q4Bytes: 5680522464, q6Bytes: 7458301152, q8Bytes: 9527502048 },
  ])('$repo 在實測與標稱顯存總量下都推薦 Q6，仍可手動選 Q8', ({ repo, q4Bytes, q6Bytes, q8Bytes }) => {
    const q4 = { ...model, repo, sizeBytes: q4Bytes }
    const q6 = { ...q4, quant: 'Q6_K', sizeBytes: q6Bytes }
    const manualQ8 = { ...q4, quant: 'Q8_0', sizeBytes: q8Bytes }
    for (const vramTotal of [15.9208984375, 16]) {
      const hw = { ...available, vramTotal }
      for (const vramFree of [15.9, 9.7, 8, 7, 2, null]) {
        expect(recommend([manualQ8, q6, q4], { ...hw, vramFree })).toBe(q6)
      }
      expect(fit(manualQ8, { ...hw, vramFree: 15.9 })).toEqual({
        label: '順暢', reason: '預估可完全由 GPU 執行，系統記憶體也有安全餘量。', shortfall: 0,
      })
      expect(fit(manualQ8, { ...hw, vramFree: 9.7 })).toEqual({
        label: '順暢', reason: '目前可用的顯示記憶體不足，預估關閉其他程式後可順暢執行。', shortfall: 0,
      })
    }
  })

  it('Q4 可分載時仍優先，總容量不足時才降量化並提醒品質', () => {
    const q3 = { ...model, quant: 'Q3_K_S', sizeBytes: 3 * GiB }
    const smallGpu = { ...available, vramTotal: 8, vramFree: 8 }
    expect(recommend([q3, model], smallGpu)).toBe(model)
    expect(recommend([{ ...q3, sizeBytes: 2 * GiB }, model], smallGpu)).toBe(model)
    const smallRam = { ...smallGpu, ramTotal: 4, ramFree: 4 }
    expect(recommend([model, q3], smallRam)).toBe(q3)
    const smallDisk = { ...available, disks: [{ drive: 'E:', total: 5, free: 5 }] }
    expect(recommend([model, q3], smallDisk)).toBe(q3)
    const splitQ3 = { ...q3, sizeBytes: 5.4 * GiB }
    const constrained = { ...smallGpu, disks: [{ drive: 'E:', total: 7, free: 7 }] }
    expect(fit(splitQ3, constrained).label).toBe('可以跑但較慢')
    expect(recommend([q2, model, splitQ3], constrained)).toBe(splitQ3)
    expect(fit({ ...q3, quant: 'Q4_0' }, available).reason).not.toContain('回答品質可能下降')
    expect(fit(q3, smallRam).reason).toContain('回答品質可能下降')
    expect(fit(model, smallGpu).reason).not.toContain('回答品質可能下降')
  })

  it('資訊不足時推薦平衡的量化並排除已知不支援的版本', () => {
    expect(recommend([q8, q2, model], null)).toBe(model)
    expect(recommend([q2, { ...model, support: 'unsupported' }], null)).toBe(q2)
    expect(recommend([q2], null)).toBe(q2)
  })
})
