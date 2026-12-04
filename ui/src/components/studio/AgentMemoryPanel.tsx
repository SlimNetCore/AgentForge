import { Trash2 } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'

import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { api, errorMessage } from '@/lib/api'
import type { AgentMemory } from '@/lib/types'
import { useLiveStore } from '@/stores/live'

/** Mémoire persistante de l'agent : notes qu'il a retenues (outil `remember`) ou que vous ajoutez, rappelées à chaque exécution. */
export function AgentMemoryPanel({ agentId }: { agentId: string }) {
  const [notes, setNotes] = useState<AgentMemory[]>([])
  const [draft, setDraft] = useState('')
  const [error, setError] = useState<string | null>(null)
  // Une note ajoutée par l'agent pendant une exécution apparaît sans recharger.
  const memorySteps = useLiveStore((s) => s.steps.filter((x) => x.kind === 'memory' && x.agent_id === agentId).length)

  const load = useCallback(() => {
    api.agentMemoryList(agentId).then(setNotes).catch((e) => setError(errorMessage(e)))
  }, [agentId])
  useEffect(load, [load, memorySteps])

  const run = (p: Promise<unknown>) => {
    setError(null)
    p.then(load).catch((e) => setError(errorMessage(e)))
  }

  return (
    <div className="grid gap-2">
      <Label>Mémoire ({notes.length})</Label>
      {notes.length === 0 && <p className="text-xs text-muted-foreground">Aucune note. L’agent en ajoute lui-même quand il apprend un fait durable ; vous pouvez aussi en écrire.</p>}
      {notes.map((n) => (
        <div key={n.id} className="flex items-start gap-1.5">
          <Input
            key={n.content}
            defaultValue={n.content}
            className="text-xs"
            onBlur={(e) => {
              const v = e.target.value.trim()
              if (v && v !== n.content) run(api.agentMemoryUpdate(n.id, v))
            }}
          />
          <Button variant="ghost" size="icon" title="Oublier cette note" onClick={() => run(api.agentMemoryDelete(n.id))}>
            <Trash2 className="size-4" />
          </Button>
        </div>
      ))}
      <div className="flex gap-1.5">
        <Input value={draft} className="text-xs" placeholder="Ajouter un fait à retenir…" onChange={(e) => setDraft(e.target.value)} />
        <Button
          variant="outline"
          disabled={!draft.trim()}
          onClick={() => {
            run(api.agentMemoryAdd(agentId, draft.trim()))
            setDraft('')
          }}
        >
          Ajouter
        </Button>
      </div>
      <p className="text-xs text-muted-foreground">Les 40 notes les plus récentes sont rappelées à l’agent au début de chaque exécution.</p>
      {error && <p className="text-xs text-destructive">{error}</p>}
    </div>
  )
}
