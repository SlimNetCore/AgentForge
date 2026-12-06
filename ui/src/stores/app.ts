import { create } from 'zustand'

import { api } from '@/lib/api'
import type { Agent, Pipeline } from '@/lib/types'

export type View = 'studio' | 'dashboard' | 'monitor' | 'knowledge' | 'assistant' | 'settings'

interface AppState {
  view: View
  setView: (view: View) => void

  agents: Agent[]
  pipelines: Pipeline[]
  /** Pipeline affiché dans le Studio. */
  pipelineId: string | null
  setPipelineId: (id: string | null) => void
  /** Agent à ouvrir dans le Studio (demandé depuis la palette de commandes). */
  focusAgentId: string | null
  focusAgent: (id: string | null) => void
  /** Demande d'ouvrir les modèles de pipeline du Studio (guide de premier lancement). */
  templatesRequested: boolean
  requestTemplates: (on: boolean) => void
  /** Exécution à afficher dans le suivi (demandée depuis la boîte des validations). */
  focusTaskId: string | null
  openTask: (id: string | null) => void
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
  focusAgentId: null,
  focusAgent: (id) => set(id ? { focusAgentId: id, view: 'studio' } : { focusAgentId: null }),
  templatesRequested: false,
  requestTemplates: (on) => set(on ? { templatesRequested: true, view: 'studio' } : { templatesRequested: false }),
  focusTaskId: null,
  openTask: (id) => set(id ? { focusTaskId: id, view: 'monitor' } : { focusTaskId: null }),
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
