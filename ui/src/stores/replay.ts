import { create } from 'zustand'

interface ReplayStore {
  /** Le rejeu d'une exécution passée est affiché sur le canevas du Studio. */
  active: boolean
  /** Exécution à rejouer ; `null` = la plus récente du pipeline affiché. */
  taskId: string | null
  start: (taskId?: string | null) => void
  setTask: (taskId: string) => void
  stop: () => void
}

/** Rejeu d'exécution : partagé entre le Studio (canevas) et le suivi (bouton « Rejouer »). */
export const useReplayStore = create<ReplayStore>((set) => ({
  active: false,
  taskId: null,
  start: (taskId = null) => set({ active: true, taskId }),
  setTask: (taskId) => set({ taskId }),
  stop: () => set({ active: false, taskId: null }),
}))
