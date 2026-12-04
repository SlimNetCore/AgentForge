import { create } from 'zustand'

import { api } from '@/lib/api'
import type { Agent, Pipeline } from '@/lib/types'

export type View = 'studio' | 'dashboard' | 'monitor' | 'knowledge' | 'settings'

interface AppState {
  view: View
  setView: (view: View) => void

  agents: Agent[]
  pipelines: Pipeline[]
  /** Pipeline affiché dans le Studio. */
  pipelineId: string | null
  setPipelineId: (id: string | null) => void
  refreshAgents: () => Promise<void>
  refreshPipelines: () => Promise<void>
}

/** État global : navigation et données de référence partagées entre les vues. */
export const useAppStore = create<AppState>((set, get) => ({
  view: 'studio',
  setView: (view) => set({ view }),

  agents: [],
  pipelines: [],
  pipelineId: null,
  setPipelineId: (pipelineId) => set({ pipelineId }),
  refreshAgents: async () => set({ agents: await api.agentList() }),
  refreshPipelines: async () => {
    const pipelines = await api.pipelineList()
    const current = get().pipelineId
    set({
      pipelines,
      pipelineId: pipelines.some((p) => p.id === current) ? current : (pipelines[0]?.id ?? null),
    })
  },
}))
