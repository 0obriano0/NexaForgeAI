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
    expect(fit(model, hardware)).toMatchObject({ label: '不建議', reason: expect.stringContaining('目前可用'), shortfall: GiB })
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
    expect(fit(model, { ...available, vramFree: null }).label).toBe('未確認')
    expect(fit({ ...model, layers: null }, { ...available, vramFree: 8 }).reason).toContain('被占用')
  })

  it('區分混合載入、顯示記憶體暫時不足與系統記憶體總量不足', () => {
    const mixed = { ...available, vramFree: 8 }
    expect(fit(model, mixed).reason).toContain('關閉其他')
    expect(fit(model, mixed)).toMatchObject({ label: '可以跑但較慢', shortfall: 0 })
    expect(fit(model, { ...mixed, vramFree: 3 })).toMatchObject({
      label: '不建議', reason: expect.stringContaining('顯示記憶體目前可用'),
      shortfall: expect.any(Number),
    })
    expect(fit(model, { ...mixed, vramTotal: 8, ramFree: 4, ramTotal: 4 })).toMatchObject({
      label: '不建議', reason: expect.stringContaining('系統記憶體總容量'),
    })
    expect(fit(model, { ...mixed, ramFree: 4 })).toMatchObject({
      label: '不建議', reason: expect.stringContaining('系統記憶體目前可用'),
    })
  })

  it('估算 MoE 專家分載與按需讀取的系統記憶體餘量', () => {
    const moe = { ...model, moe: true, sizeBytes: 24 * GiB, lazyBytes: 4 * GiB }
    const mixed = { ...available, vramTotal: 12, vramFree: 12, disks: [{ drive: 'E:\\', total: 64, free: 48 }] }
    expect(fit(moe, mixed)).toMatchObject({ label: '可以跑但較慢', reason: expect.stringContaining('MoE') })
    expect(fit(moe, { ...mixed, ramFree: 12 }).label).toBe('不建議')
    expect(fit(moe, { ...mixed, vramFree: 4 }).reason).toContain('顯示記憶體')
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
    expect(recommend(offers, { ...available, vramFree: 10 })).toBe(q2)
  })

  it('資訊不足時推薦平衡的量化並排除已知不支援的版本', () => {
    expect(recommend([q8, q2, model], null)).toBe(model)
    expect(recommend([q2, { ...model, support: 'unsupported' }], null)).toBe(q2)
    expect(recommend([q2], null)).toBe(q2)
  })
})
