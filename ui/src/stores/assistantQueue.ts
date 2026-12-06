import { create } from 'zustand'

/**
 * Messages écrits à l'Assistant pendant qu'il travaille, par conversation. Ils vivent hors de la vue : quitter la
 * rubrique (ou voir le Studio s'ouvrir tout seul sur le pipeline construit) ne les perd pas ; ils partent à la
 * fin du tour, quand on revient sur la conversation.
 */
interface QueueState {
  queues: Record<string, string[]>
  push: (session: string, message: string) => void
  /** Retire et renvoie le premier message en file. */
  shift: (session: string) => string | undefined
  remove: (session: string, index: number) => void
}

export const useAssistantQueue = create<QueueState>((set, get) => ({
  queues: {},
  push: (session, message) => set((s) => ({ queues: { ...s.queues, [session]: [...(s.queues[session] ?? []), message] } })),
  shift: (session) => {
    const [first, ...rest] = get().queues[session] ?? []
    if (first !== undefined) set((s) => ({ queues: { ...s.queues, [session]: rest } }))
    return first
  },
  remove: (session, index) => set((s) => ({ queues: { ...s.queues, [session]: (s.queues[session] ?? []).filter((_, i) => i !== index) } })),
}))
