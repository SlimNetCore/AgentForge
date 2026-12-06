import { create } from 'zustand'

import { api } from '@/lib/api'
import type { HumanRequest, PendingApproval, Skill, Task } from '@/lib/types'

interface InboxState {
  approvals: PendingApproval[]
  humans: HumanRequest[]
  /** Skills appris qui attendent d'être approuvés ou rejetés. */
  skills: Skill[]
  /** Exécutions concernées, pour afficher leur titre et leur pipeline. */
  tasks: Record<string, Task>
  open: boolean
  setOpen: (open: boolean) => void
  refresh: () => Promise<void>
}

/** Tout ce qui attend une personne, toutes exécutions confondues. */
export const useInbox = create<InboxState>((set) => ({
  approvals: [],
  humans: [],
  skills: [],
  tasks: {},
  open: false,
  setOpen: (open) => set({ open }),
  refresh: async () => {
    const [approvals, humans, skills] = await Promise.all([api.approvalsPending(), api.humanPending(), api.skillList()])
    const wanted = new Set([...approvals.map((a) => a.task_id), ...humans.map((h) => h.task_id)])
    const tasks = wanted.size > 0 ? Object.fromEntries((await api.taskList(300)).filter((t) => wanted.has(t.id)).map((t) => [t.id, t])) : {}
    set({ approvals, humans, skills: skills.filter((s) => s.status === 'pending'), tasks })
  },
}))

export const inboxCount = (s: Pick<InboxState, 'approvals' | 'humans' | 'skills'>) => s.approvals.length + s.humans.length + s.skills.length
