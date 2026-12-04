import { PenLine } from 'lucide-react'
import { useEffect, useRef } from 'react'

import type { Agent } from '@/lib/types'
import { useLiveStore } from '@/stores/live'

function Stream({ name, text }: { name: string; text: string }) {
  const box = useRef<HTMLPreElement>(null)
  // Le texte défile : on reste en bas, comme un terminal.
  useEffect(() => {
    if (box.current) box.current.scrollTop = box.current.scrollHeight
  }, [text])
  return (
    <div className="rounded-lg border border-sky-500/40 bg-sky-500/5">
      <div className="flex items-center gap-1.5 border-b border-sky-500/20 px-2 py-1 text-xs font-medium text-sky-200">
        <PenLine className="size-3.5 animate-pulse" /> {name} écrit…
      </div>
      <pre ref={box} className="max-h-48 overflow-y-auto p-2 text-xs whitespace-pre-wrap">
        {text}
      </pre>
    </div>
  )
}

/** Texte en cours d'écriture par les agents (au fil de l'eau). `taskId` limite à une exécution. */
export function LiveStreams({ agents, taskId }: { agents: Agent[]; taskId?: string }) {
  const streams = useLiveStore((s) => s.streams)
  const entries = Object.entries(streams).filter(([key, text]) => text && (!taskId || key.startsWith(`${taskId}|`)))
  if (entries.length === 0) return null
  return (
    <div className="grid gap-2">
      {entries.map(([key, text]) => {
        const agentId = key.split('|')[1]
        return <Stream key={key} name={agents.find((a) => a.id === agentId)?.name ?? 'Agent'} text={text} />
      })}
    </div>
  )
}
