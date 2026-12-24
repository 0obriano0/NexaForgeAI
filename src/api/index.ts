import { invoke, isTauri } from '@tauri-apps/api/core'

export type Snapshot = {
  cpuName: string | null
  cores: number | null
  threads: number | null
  cpuUsage: number | null
  gpuName: string | null
  gpuUsage: number | null
  gpuTemp: number | null
  vramTotal: number | null
  vramFree: number | null
  ramTotal: number | null
  ramFree: number | null
  os: string | null
  cuda: boolean | null
  vulkan: boolean | null
  disks: { drive: string; free: number; total: number }[]
}

export type Settings = {
  interval: 1 | 2 | 5
  modelDir: string
  cacheDir: string
  collapsed: boolean
}

export async function hardwareSnapshot(): Promise<Snapshot> {
  if (!isTauri()) throw new Error('無法取得硬體資料，請在桌面應用程式中使用。')
  return invoke<Snapshot>('hardware_snapshot')
}

export async function loadSettings(): Promise<Settings> {
  if (!isTauri()) throw new Error('無法取得設定，請在桌面應用程式中使用。')
  return invoke<Settings>('load_settings')
}

export async function saveSettings(settings: Settings): Promise<Settings> {
  if (!isTauri()) throw new Error('無法儲存設定，請在桌面應用程式中使用。')
  return invoke<Settings>('save_settings', { settings })
}

export async function defaultModelDir(): Promise<string> {
  if (!isTauri()) return ''
  return invoke<string>('default_model_dir')
}

export async function chooseFolder(current: string): Promise<string | null> {
  if (!isTauri()) throw new Error('請在桌面應用程式中選擇資料夾。')
  return invoke<string | null>('choose_folder', { current })
}
