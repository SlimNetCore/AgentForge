import { Bug, Check, ChevronDown, ChevronRight, MessageCircleQuestion, Play, ShieldAlert, Square, StepForward, X } from 'lucide-react'
import { useState } from 'react'

import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Textarea } from '@/components/ui/textarea'
import { api, errorMessage } from '@/lib/api'
import type { Agent, HumanRequest } from '@/lib/types'

/** Débogueur : l'exécution est arrêtée avant un agent ; sa consigne est visible et modifiable. */
function BreakpointPanel({ request, busy, error, collapsible, onSend }: { request: HumanRequest; busy: boolean; error: string | null; collapsible: boolean; onSend: (answer: string) => void }) {
  const [expanded, setExpanded] = useState(!collapsible)
  const [input, setInput] = useState(request.detail)
  const edited = input !== request.detail
  const answer = (action: 'continue' | 'step' | 'stop') => onSend(JSON.stringify(edited && action !== 'stop' ? { action, input } : { action }))
  return (
    <div className="rounded-lg border border-state-waiting/50 bg-state-waiting/5 p-3" data-testid="breakpoint-panel">
      <div className="mb-2 flex items-center gap-2 text-sm font-medium text-state-waiting">
        <Bug className="size-4" /> {request.title}
      </div>
      <button type="button" className="mb-1 flex items-center gap-1 text-xs text-muted-foreground hover:text-foreground" aria-expanded={expanded} onClick={() => setExpanded((v) => !v)}>
        {expanded ? <ChevronDown className="size-3.5" /> : <ChevronRight className="size-3.5" />} {expanded ? 'Masquer la consigne' : 'Voir et corriger la consigne que l’agent va recevoir'}
      </button>
      {expanded && (
        <>
          <Textarea className="max-h-72 min-h-32 font-mono text-xs" value={input} onChange={(e) => setInput(e.target.value)} />
          <p className="mt-1 text-[11px] text-muted-foreground">
            {edited ? 'Consigne modifiée : l’agent recevra votre version.' : 'C’est exactement ce que l’agent va recevoir (tâche et sorties des agents précédents). Vous pouvez la corriger avant de continuer.'}
            {edited && (
              <button type="button" className="ml-2 underline" onClick={() => setInput(request.detail)}>
                Rétablir
              </button>
            )}
          </p>
        </>
      )}
      <div className="mt-2 flex flex-wrap items-center gap-2">
        <Button size="sm" disabled={busy} title="Lancer cet agent puis s’arrêter avant le suivant" onClick={() => answer('step')}>
          <StepForward className="size-3.5" /> Pas suivant
        </Button>
        <Button size="sm" variant="secondary" disabled={busy} title="Poursuivre jusqu’au prochain point d’arrêt" onClick={() => answer('continue')}>
          <Play className="size-3.5" /> Continuer
        </Button>
        <Button size="sm" variant="destructive" disabled={busy} onClick={() => answer('stop')}>
          <Square className="size-3.5" /> Arrêter
        </Button>
      </div>
      {error && <p className="mt-2 text-xs text-destructive">{error}</p>}
    </div>
  )
}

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

  if (request.kind === 'breakpoint') {
    return <BreakpointPanel request={request} busy={busy} error={error} collapsible={collapsible} onSend={(a) => void send(a)} />
  }

  if (request.kind === 'confirmation') {
    return (
      <div className="rounded-lg border border-state-waiting/50 bg-state-waiting/5 p-3">
        <div className="mb-2 flex items-center gap-2 text-sm font-medium text-state-waiting">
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
    <div className="rounded-lg border border-state-waiting/50 bg-state-waiting/5 p-3">
      <div className="mb-1 flex items-center gap-2 text-sm font-medium text-state-waiting">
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
