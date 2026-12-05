import { Check, ChevronDown, ChevronRight, MessageCircleQuestion, ShieldAlert, X } from 'lucide-react'
import { useState } from 'react'

import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Textarea } from '@/components/ui/textarea'
import { api, errorMessage } from '@/lib/api'
import type { Agent, HumanRequest } from '@/lib/types'

/** Un agent attend l'humain : il pose une question, ou demande l'accord pour une action sensible. */
export function HumanPanel({ request, agents, onDone, collapsible = false }: { request: HumanRequest; agents: Agent[]; onDone: () => void; collapsible?: boolean }) {
  // Détail de l'action replié (Studio) : un clic le déroule.
  const [expanded, setExpanded] = useState(!collapsible)
  const [text, setText] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const name = agents.find((a) => a.id === request.agent_id)?.name ?? 'Un agent'

  const send = async (answer: string) => {
    setBusy(true)
    setError(null)
    try {
      await api.humanAnswer(request.id, answer)
      onDone()
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setBusy(false)
    }
  }

  if (request.kind === 'confirmation') {
    return (
      <div className="rounded-lg border border-orange-500/50 bg-orange-500/5 p-3">
        <div className="mb-2 flex items-center gap-2 text-sm font-medium text-orange-200">
          <ShieldAlert className="size-4" /> {name} demande votre accord — {request.title}
        </div>
        {collapsible && (
          <button type="button" className="mb-1 flex items-center gap-1 text-xs text-muted-foreground hover:text-foreground" aria-expanded={expanded} onClick={() => setExpanded((v) => !v)}>
            {expanded ? <ChevronDown className="size-3.5" /> : <ChevronRight className="size-3.5" />} {expanded ? 'Masquer le détail' : 'Voir le détail de l’action'}
          </button>
        )}
        {expanded && <pre className="max-h-56 overflow-auto rounded bg-black/30 p-2 text-xs whitespace-pre-wrap">{request.detail}</pre>}
        <div className="mt-2 flex flex-wrap items-center gap-2">
          <Button size="sm" disabled={busy} onClick={() => void send('approve')}>
            <Check className="size-3.5" /> Autoriser
          </Button>
          <Button size="sm" variant="secondary" disabled={busy} title="Plus de confirmation pour cet outil jusqu’à la fermeture de l’application" onClick={() => void send('approve_session')}>
            <Check className="size-3.5" /> Autoriser pour la session
          </Button>
          <Input className="max-w-sm" value={text} placeholder="Raison du refus (transmise à l’agent)" onChange={(e) => setText(e.target.value)} />
          <Button size="sm" variant="destructive" disabled={busy} onClick={() => void send(`deny: ${text.trim()}`)}>
            <X className="size-3.5" /> Refuser
          </Button>
        </div>
        {error && <p className="mt-2 text-xs text-destructive">{error}</p>}
      </div>
    )
  }

  return (
    <div className="rounded-lg border border-sky-500/50 bg-sky-500/5 p-3">
      <div className="mb-1 flex items-center gap-2 text-sm font-medium text-sky-200">
        <MessageCircleQuestion className="size-4" /> {name} vous pose une question
      </div>
      <p className="text-sm">{request.title}</p>
      {request.detail && <p className="mt-1 text-xs whitespace-pre-wrap text-muted-foreground">{request.detail}</p>}
      <Textarea className="mt-2 min-h-16 text-sm" value={text} placeholder="Votre réponse…" onChange={(e) => setText(e.target.value)} />
      <div className="mt-2 flex items-center gap-2">
        <Button size="sm" disabled={busy || !text.trim()} onClick={() => void send(text.trim())}>
          Répondre
        </Button>
        <Button size="sm" variant="ghost" disabled={busy} title="L’agent poursuit avec sa meilleure hypothèse" onClick={() => void send('Pas de réponse disponible : fais au mieux avec une hypothèse raisonnable et signale-la.')}>
          Laisser l’agent décider
        </Button>
      </div>
      {error && <p className="mt-2 text-xs text-destructive">{error}</p>}
    </div>
  )
}
