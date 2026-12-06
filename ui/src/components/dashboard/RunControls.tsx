import { Check, Hand, Play, Square, X } from 'lucide-react'
import { useEffect, useState } from 'react'

import { DiffView } from '@/components/DiffView'
import { Button } from '@/components/ui/button'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { Textarea } from '@/components/ui/textarea'
import { api, errorMessage } from '@/lib/api'
import type { Agent, PendingApproval, Task } from '@/lib/types'

/** Arrêter une exécution en cours, ou reprendre une exécution échouée / annulée. */
export function RunControls({ task, status }: { task: Task; status: Task['status'] }) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const active = status === 'running' || status === 'pending'
  const resumable = status === 'failed' || status === 'cancelled'

  const run = async (f: () => Promise<unknown>) => {
    setBusy(true)
    setError(null)
    try {
      await f()
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setBusy(false)
    }
  }

  if (!active && !resumable) return null
  return (
    <div className="flex items-center gap-2">
      {active && (
        <Button size="sm" variant="destructive" disabled={busy} onClick={() => void run(() => api.taskCancel(task.id))}>
          <Square className="size-3.5" /> Arrêter
        </Button>
      )}
      {resumable && (
        <Button size="sm" disabled={busy} title="Reprend les agents qui n’ont pas terminé, à partir de leur état d’avancement enregistré" onClick={() => void run(() => api.taskResume(task.id))}>
          <Play className="size-3.5" /> Reprendre
        </Button>
      )}
      {error && <span className="text-xs text-destructive">{error}</span>}
    </div>
  )
}

/** Validation humaine : le pipeline est en pause, l'humain approuve (en corrigeant au besoin) ou rejette avec des retours. */
export function ApprovalPanel({ approval, agents, onDone }: { approval: PendingApproval; agents: Agent[]; onDone: () => void }) {
  const [text, setText] = useState(approval.content)
  const [feedback, setFeedback] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  useEffect(() => setText(approval.content), [approval.content])

  const name = (id: string) => agents.find((a) => a.id === id)?.name ?? (id === 'platform-orchestrator' ? 'Orchestrateur AgentForge' : 'Agent')
  const edited = text !== approval.content

  const decide = async (approve: boolean) => {
    setBusy(true)
    setError(null)
    try {
      await api.approvalDecide(approval.task_id, approval.from_agent_id, approve, approve && edited ? text : null, approve ? null : feedback)
      onDone()
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="rounded-lg border border-state-waiting/50 bg-state-waiting/5 p-3">
      <div className="mb-2 flex items-center gap-2 text-sm font-medium text-state-waiting">
        <Hand className="size-4" /> Validation requise : la sortie de {name(approval.from_agent_id)} attend votre accord avant de passer à {name(approval.to_agent_id)}
      </div>
      <Tabs defaultValue="edit" className="gap-2">
        <TabsList>
          <TabsTrigger value="edit">Sortie (modifiable)</TabsTrigger>
          {edited && <TabsTrigger value="diff">Vos modifications</TabsTrigger>}
          <TabsTrigger value="reject">Rejeter avec des retours</TabsTrigger>
        </TabsList>
        <TabsContent value="edit">
          <Textarea className="max-h-[36vh] min-h-40 font-mono text-xs" value={text} onChange={(e) => setText(e.target.value)} />
          <div className="mt-2 flex items-center gap-2">
            <Button size="sm" disabled={busy} onClick={() => void decide(true)}>
              <Check className="size-3.5" /> {edited ? 'Approuver avec mes modifications' : 'Approuver'}
            </Button>
            {edited && (
              <Button size="sm" variant="ghost" onClick={() => setText(approval.content)}>
                Annuler mes modifications
              </Button>
            )}
          </div>
        </TabsContent>
        {edited && (
          <TabsContent value="diff">
            <DiffView before={approval.content} after={text} beforeLabel={`Sortie de ${name(approval.from_agent_id)}`} afterLabel="Votre version" />
          </TabsContent>
        )}
        <TabsContent value="reject">
          <Textarea className="min-h-24 text-sm" placeholder="Ce qu’il faut corriger…" value={feedback} onChange={(e) => setFeedback(e.target.value)} />
          <Button size="sm" variant="destructive" className="mt-2" disabled={busy || !feedback.trim()} onClick={() => void decide(false)}>
            <X className="size-3.5" /> Rejeter et faire corriger par {name(approval.from_agent_id)}
          </Button>
        </TabsContent>
      </Tabs>
      {error && <p className="mt-2 text-xs text-destructive">{error}</p>}
    </div>
  )
}
