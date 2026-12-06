import { ChevronDown, ChevronRight, Hourglass, PenLine } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'

import type { Agent } from '@/lib/types'
import { cn } from '@/lib/utils'
import { useLiveStore } from '@/stores/live'

/** Sans nouveau texte depuis ce délai, l'agent n'écrit plus : il attend un outil ou le modèle. */
const WRITING_MS = 2500

function Stream({ name, text, writing }: { name: string; text: string; writing: boolean }) {
  const box = useRef<HTMLPreElement>(null)
  // Replié dès que l'agent cesse d'écrire, sauf si l'utilisateur a choisi lui-même.
  const [forced, setForced] = useState<boolean | null>(null)
  const open = forced ?? writing
  // Le texte défile : on reste en bas, comme un terminal.
  useEffect(() => {
    if (box.current) box.current.scrollTop = box.current.scrollHeight
  }, [text, open])
  const Chevron = open ? ChevronDown : ChevronRight
  return (
    <div className={cn('rounded-lg border transition-colors', writing ? 'border-state-running bg-state-running/10 shadow-[0_0_0_1px] shadow-state-running/40' : 'border-border bg-card/40')} data-testid="stream" data-writing={writing}>
      <button type="button" className={cn('flex w-full items-center gap-1.5 px-2 py-1 text-left text-xs font-medium', writing ? 'text-state-running' : 'text-muted-foreground')} onClick={() => setForced(!open)}>
        <Chevron className="size-3.5 shrink-0" />
        {writing ? <PenLine className="size-3.5 shrink-0 animate-pulse" /> : <Hourglass className="size-3.5 shrink-0" />}
        <span className="shrink-0">{writing ? `${name} écrit…` : `${name} — en pause (outil ou modèle en attente)`}</span>
        {!open && <span className="min-w-0 flex-1 truncate font-normal opacity-70">{text.trim().split('\n').pop()}</span>}
      </button>
      {open && (
        <pre ref={box} className={cn('overflow-y-auto border-t p-2 text-xs whitespace-pre-wrap', writing ? 'max-h-56 border-state-running/20' : 'max-h-32 text-muted-foreground')}>
          {text}
        </pre>
      )}
    </div>
  )
}

/**
 * Texte en cours d'écriture par les agents (au fil de l'eau). `taskId` limite à une exécution. L'agent
 * qui écrit est mis en avant et placé en tête ; les autres sont repliés sur une ligne, et un agent qui a
 * terminé disparaît (sa réponse est dans son tour).
 */
export function LiveStreams({ agents, taskId }: { agents: Agent[]; taskId?: string }) {
  const streams = useLiveStore((s) => s.streams)
  const streamAt = useLiveStore((s) => s.streamAt)
  const entries = Object.entries(streams).filter(([key, text]) => text && (!taskId || key.startsWith(`${taskId}|`)))
  // Horloge : fait passer un agent de « écrit » à « en pause » sans attendre un nouvel événement.
  const [now, setNow] = useState(() => Date.now())
  const some = entries.length > 0
  useEffect(() => {
    if (!some) return
    const t = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(t)
  }, [some])
  if (!some) return null
  const rows = entries.map(([key, text]) => ({ key, text, at: streamAt[key] ?? 0 })).map((r) => ({ ...r, writing: now - r.at < WRITING_MS }))
  // Celui qui écrit d'abord ; l'ordre des autres ne bouge pas, pour que la liste ne saute pas.
  rows.sort((a, b) => Number(b.writing) - Number(a.writing))
  return (
    <div className="grid gap-1.5">
      {rows.map((r) => {
        const agentId = r.key.split('|')[1]
        return <Stream key={r.key} name={agents.find((a) => a.id === agentId)?.name ?? (agentId === 'platform-orchestrator' ? 'Orchestrateur AgentForge' : 'Agent')} text={r.text} writing={r.writing} />
      })}
    </div>
  )
}
