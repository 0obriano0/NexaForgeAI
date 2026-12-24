import type { Snapshot } from './api'
import type { Offer } from './api/store'
import { budget, initial, reserve } from './chats'

type Label = '順暢' | '可以跑但較慢' | '不建議' | '未確認'
type Fit = { label: Label; reason: string; shortfall: number }
type Capacity = { total?: number | null; free?: number | null }

const GiB = 1024 ** 3
const ramReserve = 2

function result(label: Label, reason: string, shortfall = 0): Fit {
  return { label, reason, shortfall: Math.ceil(shortfall * GiB) }
}

function known(value: number | null | undefined): value is number {
  return value != null && Number.isFinite(value) && value >= 0
}

function capacity(name: string, needed: number, { total, free }: Capacity): Fit | undefined {
  if (known(total) && total < needed) {
    return result('不建議', `預估${name}總容量不足，已計入安全餘量。`, needed - total)
  }
  if (!known(free)) return result('未確認', `無法取得目前可用的${name}。`)
  if (free < needed) {
    return result('不建議', `預估${name}目前可用容量不足，請先釋放空間再試。`, needed - free)
  }
}

function drive(path: string): string | undefined {
  // Match the Windows volume root, including extended-length drive paths.
  return path.replace(/^\\\\\?\\/, '').match(/^[a-z]:(?=[\\/]|$)/i)?.[0].toUpperCase()
}

function plans(offer: Offer) {
  const layers = offer.layers != null && Number.isSafeInteger(offer.layers) && offer.layers > 1 ? offer.layers : 1
  const lazyBytes = offer.lazyBytes > 0 && offer.lazyBytes < offer.sizeBytes ? offer.lazyBytes : 0
  const model = { ...offer, layers, lazyBytes }
  function estimate(offloaded: number) {
    const prefs = offloaded === 0 ? initial : offer.moe
      ? { ...initial, moeMode: 'manual' as const, cpuPercent: offloaded * 100 / layers }
      : { ...initial, hybrid: true, percent: 96 - offloaded }
    const load = budget(model, prefs)
    return {
      vram: load.vram + reserve,
      ram: load.ram + ramReserve + (model.lazyBytes ? 4 : 0),
    }
  }
  return { estimate, maxOffload: layers === 1 ? 0 : offer.moe ? layers : 95 }
}

function memoryFit(offer: Offer, hw: Snapshot): Fit {
  const { estimate, maxOffload } = plans(offer)
  const gpu = { total: hw.vramTotal, free: hw.vramFree }
  const system = { total: hw.ramTotal, free: hw.ramFree }
  function firstPlan(limit: number) {
    let first = 0
    let last = maxOffload
    while (first < last) {
      const mid = first + Math.floor((last - first) / 2)
      if (estimate(mid).vram <= limit) last = mid
      else first = mid + 1
    }
    return first
  }

  // More offloading frees GPU memory but consumes more system memory.
  const minimumRam = capacity('系統記憶體', estimate(0).ram, system)
  const minimumGpu = capacity('顯示記憶體', estimate(maxOffload).vram, gpu)
  if (known(gpu.total) && gpu.total >= estimate(maxOffload).vram) {
    const totalRam = capacity('系統記憶體', estimate(firstPlan(gpu.total)).ram, {
      total: system.total,
      free: system.total,
    })
    if (totalRam?.label === '不建議') return totalRam
  }
  if (minimumRam?.label === '不建議') return minimumRam
  if (minimumGpu?.label === '不建議' && offer.layers == null) {
    if (known(gpu.total) && estimate(0).vram <= gpu.total) {
      return result('不建議', '預估顯示記憶體總量足夠，目前有部分被占用。請先關閉其他使用 GPU 的程式。', minimumGpu.shortfall / GiB)
    }
    return result('未確認', '預估全 GPU 載入的顯示記憶體不足，缺少模型層數可供評估分載。')
  }
  if (minimumGpu) return minimumGpu
  if (!known(gpu.free)) return result('未確認', '無法取得目前可用的顯示記憶體。')
  const offloaded = firstPlan(Math.min(gpu.free, known(gpu.total) ? gpu.total : Infinity))
  const ram = capacity('系統記憶體', estimate(offloaded).ram, { free: system.free })
  if (ram) return ram
  if (offloaded > 0 && known(gpu.total) && estimate(0).vram <= gpu.total) {
    return result('可以跑但較慢', '預估顯示記憶體總量足夠，目前有部分被占用。關閉其他使用 GPU 的程式可減少分載。')
  }
  return offloaded === 0
    ? result('順暢', '預估可完全由 GPU 執行，系統記憶體也有安全餘量。')
    : result('可以跑但較慢', offer.moe
      ? '預估需由 CPU 分擔部分 MoE 專家運算，回覆速度可能較慢。'
      : '預估需由 CPU 分擔部分模型運算，回覆速度可能較慢。')
}

export function fit(offer: Offer, hw: Snapshot | null | undefined): Fit {
  if (offer.blocked) return result('不建議', offer.blocked)
  if (offer.support === 'unsupported') return result('不建議', '目前的對話引擎不支援這個模型。')
  if (hw?.cuda === false) return result('不建議', '這台電腦沒有可用的 CUDA GPU。')
  if (!hw) return result('未確認', '無法取得電腦的硬體資料。')
  if (!known(offer.sizeBytes) || offer.sizeBytes === 0) return result('未確認', '無法取得模型大小。')

  const destination = drive(offer.destination)
  const disk = destination && hw.disks.find(item => drive(item.drive) === destination)
  const size = offer.sizeBytes / GiB
  const storage = offer.installed ? undefined : capacity('儲存磁碟', size + Math.max(1, size * 0.05), disk || {})
  if (storage?.label === '不建議') return storage
  if (hw.cuda !== true) return result('未確認', '無法確認 CUDA GPU 是否可用。')
  const memory = memoryFit(offer, hw)
  if (memory.label === '不建議') return memory
  if (offer.support !== 'supported') return result(memory.label, `引擎支援未確認。${memory.reason}`, memory.shortfall / GiB)
  return storage ?? memory
}

const labels: Record<Label, number> = { 順暢: 3, '可以跑但較慢': 2, 未確認: 1, 不建議: 0 }

function quality(quant: string): number {
  const name = quant.trim().toUpperCase()
  if (name === 'F32') return 32
  if (name === 'F16' || name === 'BF16') return 16
  if (name === 'MXFP4' || name === 'NVFP4') return 4.5
  const match = /^(I?Q)([1-8])(?:_|$)/.exec(name)
  if (!match) return 0
  const variant = /_L$/.test(name) ? 0.3 : /_M$/.test(name) ? 0.2 : /_S$/.test(name) ? 0.1 : 0
  return Number(match[2]) + variant + (match[1] === 'Q' ? 0.05 : 0)
}

export function recommend(offers: Offer[], hw: Snapshot | null | undefined): Offer {
  const ranked = offers.map(offer => ({ offer, fit: fit(offer, hw), quality: quality(offer.quant) }))
  ranked.sort((a, b) => {
    const tier = labels[b.fit.label] - labels[a.fit.label]
    if (tier) return tier
    if (a.fit.label === '不建議') {
      const unavailable = (offer: Offer) => Number(!!offer.blocked || offer.support === 'unsupported')
      return unavailable(a.offer) - unavailable(b.offer)
        || a.fit.shortfall - b.fit.shortfall
        || a.offer.sizeBytes - b.offer.sizeBytes
    }
    if (a.fit.label === '未確認') {
      const distance = (score: number) => Math.abs(score - 4.25)
      return Number(b.offer.support === 'supported') - Number(a.offer.support === 'supported')
        || distance(a.quality) - distance(b.quality)
        || a.offer.sizeBytes - b.offer.sizeBytes
    }
    if (a.offer.support !== 'supported' && b.offer.support !== 'supported') {
      return Math.abs(a.quality - 4.25) - Math.abs(b.quality - 4.25)
    }
    return Number(b.offer.support === 'supported') - Number(a.offer.support === 'supported') || b.quality - a.quality || Number(!!b.offer.installed) - Number(!!a.offer.installed) || a.offer.sizeBytes - b.offer.sizeBytes
  })
  return ranked[0].offer
}
