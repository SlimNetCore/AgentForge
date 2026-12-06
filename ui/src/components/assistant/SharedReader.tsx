import { Bot, Copy, Eye, User } from 'lucide-react'
import { useEffect, useMemo, useState } from 'react'

import { Markdown } from '@/components/chat/Markdown'
import { Button } from '@/components/ui/button'
import { api, errorMessage, type AssistantSession, type SharedSessionView } from '@/lib/api'
import type { AgentStep } from '@/lib/types'

import { ActionCard } from './ActionCard'
import { cardsFromSteps } from './cards'
import { splitSuggestions } from './suggestions'

interface Props {
  sessionId: string
  /** La copie est créée : l'appelant l'ouvre. */
  onForked: (copy: AssistantSession) => void
  /** La conversation n'est plus partagée (ou a disparu). */
  onGone: () => void
}

/** Conversation d'un collègue, en lecture seule : on la voit se dérouler, on peut la reprendre à son compte. */
export function SharedReader({ sessionId, onForked, onGone }: Props) {
  const [view, setView] = useState<SharedSessionView | null>(null)
  const [steps, setSteps] = useState<AgentStep[]>([])
  const [error, setError] = useState<string | null>(null)
  const [copying, setCopying] = useState(false)
  const running = view?.session.running_task ?? null

  // Relecture régulière : les nouveaux tours, et l'état de l'Assistant du collègue.
  useEffect(() => {
    let cancelled = false
    const load = () =>
      void api
        .assistantSessionSharedGet(sessionId)
        .then((v) => !cancelled && setView(v))
        .then(() => !cancelled && setError(null))
        .catch((e) => {
          if (cancelled) return
          // Seule la disparition du partage ferme la vue ; une panne passagère se réessaie au tick suivant.
          if (/not found|introuvable/i.test(errorMessage(e))) onGone()
          else setError(errorMessage(e))
        })
    load()
    const timer = window.setInterval(load, 3000)
    return () => {
      cancelled = true
      window.clearInterval(timer)
    }
  }, [sessionId, onGone])

  // Actions du tour en cours, lues comme n'importe quelle tâche.
  useEffect(() => {
    setSteps([])
    if (!running) return
    let cancelled = false
    const load = () => void api.taskSteps(running).then((s) => !cancelled && setSteps(s)).catch(() => undefined)
    load()
    const timer = window.setInterval(load, 2000)
    return () => {
      cancelled = true
      window.clearInterval(timer)
    }
  }, [running])
  const cards = useMemo(() => cardsFromSteps(steps), [steps])

  const fork = async () => {
    setCopying(true)
    try {
      onForked(await api.assistantSessionFork(sessionId))
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setCopying(false)
    }
  }

  return (
    <div className="flex min-w-0 flex-1 flex-col" data-testid="assistant-shared">
      <div className="flex flex-wrap items-center gap-3 border-b bg-muted/40 p-3 text-sm">
        <Eye className="size-4 text-muted-foreground" />
        <span className="font-medium">{view?.session.title || 'Conversation partagée'}</span>
        <span className="text-xs text-muted-foreground">Lecture seule{view ? ` · de ${view.owner_name}` : ''}</span>
        <Button size="sm" className="ml-auto" disabled={!view || copying} onClick={() => void fork()} title="Crée votre propre conversation avec ce texte ; l’Assistant y agira avec vos droits">
          <Copy className="size-3.5" /> Reprendre à mon compte
        </Button>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto p-4">
        <div className="mx-auto grid max-w-3xl gap-4">
          {error && <p className="rounded border border-state-error/40 bg-state-error/10 p-2 text-xs text-state-error">{error}</p>}
          {view?.turns.map((t) => (
            <div key={t.id} className="flex gap-3" data-testid={`assistant-shared-turn-${t.role}`}>
              <span className="mt-0.5 flex size-7 shrink-0 items-center justify-center rounded-lg bg-primary/15 text-primary">{t.role === 'user' ? <User className="size-4" /> : <Bot className="size-4" />}</span>
              <div className="min-w-0 flex-1">
                {t.error ? <pre className="rounded border border-state-error/40 bg-state-error/10 p-2 text-xs whitespace-pre-wrap text-state-error">{t.content}</pre> : <Markdown text={splitSuggestions(t.content).text} />}
              </div>
            </div>
          ))}
          {running && (
            <div className="flex gap-3" data-testid="assistant-shared-working">
              <span className="mt-0.5 flex size-7 shrink-0 items-center justify-center rounded-lg bg-state-waiting/15 text-state-waiting">
                <Bot className="size-4 animate-pulse" />
              </span>
              <div className="grid min-w-0 flex-1 gap-1.5 text-xs">
                <span className="text-state-waiting">L’assistant de {view?.owner_name} travaille…</span>
                {cards.map((c) => (
                  <ActionCard key={c.id} card={c} />
                ))}
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  )
}
