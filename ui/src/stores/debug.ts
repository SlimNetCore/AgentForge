import { create } from 'zustand'

import { api } from '@/lib/api'

interface DebugState {
  /** Agents portant un point d'arrêt, par pipeline. */
  breakpoints: Record<string, string[]>
  load: (pipelineId: string) => Promise<void>
  toggle: (pipelineId: string, agentId: string) => Promise<void>
}

const key = (pipelineId: string) => `breakpoints:${pipelineId}`

/** Points d'arrêt du débogueur : enregistrés dans les réglages, lus par le moteur avant chaque agent. */
export const useDebugStore = create<DebugState>((set, get) => ({
  breakpoints: {},
  load: async (pipelineId) => {
    const v = await api.settingsGet<{ agents?: string[] }>(key(pipelineId)).catch(() => null)
    set((s) => ({ breakpoints: { ...s.breakpoints, [pipelineId]: v?.agents ?? [] } }))
  },
  toggle: async (pipelineId, agentId) => {
    const current = get().breakpoints[pipelineId] ?? []
    const next = current.includes(agentId) ? current.filter((a) => a !== agentId) : [...current, agentId]
    set((s) => ({ breakpoints: { ...s.breakpoints, [pipelineId]: next } }))
    await api.settingsSet(key(pipelineId), { agents: next })
  },
}))
