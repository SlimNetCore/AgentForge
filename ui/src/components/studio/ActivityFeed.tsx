import { AlertTriangle, Brain, CheckCircle2, Gavel, MessageCircleQuestion, RotateCw, Users, CircleDot, ListChecks, LogIn, Wrench } from 'lucide-react'
import { useEffect, useRef } from 'react'

import { LiveStreams } from '@/components/LiveStreams'
import type { Agent } from '@/lib/types'
import { cn } from '@/lib/utils'
import { useLiveStore } from '@/stores/live'

const META: Record<string, { label: string; icon: typeof Brain; color: string }> = {
  input: { label: 'Reçoit la tâche', icon: LogIn, color: 'text-blue-300' },
  decision: { label: 'Décision autonome', icon: Gavel, color: 'text-fuchsia-300' },
  memory: { label: 'Note mémorisée', icon: Brain, color: 'text-teal-300' },
  shared_memory: { label: 'Note partagée avec l’équipe', icon: Brain, color: 'text-teal-300' },
  question: { label: 'Question à l’humain', icon: MessageCircleQuestion, color: 'text-sky-300' },
  answer: { label: 'Réponse de l’humain', icon: MessageCircleQuestion, color: 'text-sky-200' },
  delegation: { label: 'Délégation à', icon: Users, color: 'text-indigo-300' },
  retry: { label: 'Nouvelle tentative', icon: RotateCw, color: 'text-orange-300' },
  fallback: { label: 'Repli de modèle', icon: RotateCw, color: 'text-orange-300' },
  schema: { label: 'Format à corriger', icon: RotateCw, color: 'text-orange-300' },
  guard: { label: 'Garde-fou', icon: RotateCw, color: 'text-sky-300' },
  plan: { label: 'Plan', icon: ListChecks, color: 'text-sky-300' },
  reflection: { label: 'Réflexion', icon: Brain, color: 'text-violet-300' },
  tool_call: { label: 'Appel d’outil', icon: Wrench, color: 'text-amber-300' },
  observation: { label: 'Résultat d’outil', icon: CircleDot, color: 'text-slate-300' },
  final: { label: 'Réponse finale', icon: CheckCircle2, color: 'text-state-success' },
}

/** Flux en direct de ce que font les agents (plan, outils, réponses), du plus récent au plus ancien. */
export function ActivityFeed({ agents }: { agents: Agent[] }) {
  const steps = useLiveStore((s) => s.steps).filter((s) => s.kind !== 'usage')
  const top = useRef<HTMLDivElement>(null)
  useEffect(() => {
    top.current?.scrollIntoView({ block: 'nearest' })
  }, [steps.length])
  const nameOf = (id: string) => agents.find((a) => a.id === id)?.name ?? (id === 'platform-orchestrator' ? 'Orchestrateur AgentForge' : 'Agent')

  if (steps.length === 0) {
    return <p className="p-4 text-sm text-muted-foreground">Rien en cours. Lancez le pipeline : chaque action des agents apparaîtra ici en direct.</p>
  }
  return (
    <ul className="flex flex-col gap-1.5 p-3">
      <LiveStreams agents={agents} />
      <div ref={top} />
      {[...steps].reverse().slice(0, 150).map((s) => {
        const m = META[s.kind] ?? META.reflection
        const Icon = s.is_error ? AlertTriangle : m.icon
        return (
          <li key={s.id} className={cn('rounded-md border bg-card/40 p-2 text-xs', s.is_error && 'border-state-error/40')}>
            <div className="flex items-center gap-1.5">
              <Icon className={cn('size-3.5 shrink-0', s.is_error ? 'text-state-error' : m.color)} />
              <span className="font-medium">{nameOf(s.agent_id)}</span>
              <span className="text-muted-foreground">· {m.label}</span>
              {s.name && <code className="rounded bg-muted px-1">{s.name}</code>}
            </div>
            <div className="mt-1 line-clamp-3 whitespace-pre-wrap text-muted-foreground">{s.content}</div>
          </li>
        )
      })}
    </ul>
  )
}
