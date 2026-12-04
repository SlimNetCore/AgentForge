import { Trash2, Unlink } from 'lucide-react'
import { useEffect, useState } from 'react'

import { SimpleSelect } from '@/components/SimpleSelect'
import { ModelPicker } from './ModelPicker'
import { AgentBench } from './AgentBench'
import { AgentTools } from './AgentTools'
import { AgentMemoryPanel } from './AgentMemoryPanel'
import { VersionHistory, agentAsText } from '@/components/VersionHistory'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Separator } from '@/components/ui/separator'
import { Textarea } from '@/components/ui/textarea'
import { api, errorMessage } from '@/lib/api'
import type { Agent, LlmProvider, Skill } from '@/lib/types'

const PROVIDERS = [
  { value: 'ollama' as const, label: 'Ollama (local)' },
  { value: 'openai' as const, label: 'OpenAI' },
  { value: 'anthropic' as const, label: 'Anthropic' },
]

interface Props {
  agent: Agent
  onChanged: () => void
  onDeleted: () => void
  onRemoveFromPipeline?: () => void
}

export function AgentEditor({ agent, onChanged, onDeleted, onRemoveFromPipeline }: Props) {
  const [draft, setDraft] = useState(agent)
  const [error, setError] = useState<string | null>(null)
  const [skills, setSkills] = useState<Skill[]>([])
  const [applied, setApplied] = useState<Set<string>>(new Set())

  useEffect(() => {
    setDraft(agent)
  }, [agent])
  useEffect(() => {
    let cancelled = false
    void (async () => {
      const [all, mine] = await Promise.all([api.skillList(), api.skillListForAgent(agent.id)])
      if (cancelled) return
      setSkills(all.filter((s) => s.status === 'approved'))
      setApplied(new Set(mine.map((s) => s.id)))
    })()
    return () => {
      cancelled = true
    }
  }, [agent.id])

  const set = <K extends keyof Agent>(k: K, v: Agent[K]) => setDraft((d) => ({ ...d, [k]: v }))
  const dirty = JSON.stringify(draft) !== JSON.stringify(agent)

  const run = async (fn: () => Promise<unknown>) => {
    setError(null)
    try {
      await fn()
    } catch (e) {
      setError(errorMessage(e))
    }
  }

  const toggleSkill = (s: Skill) =>
    run(async () => {
      const on = applied.has(s.id)
      await (on ? api.skillUnassign(agent.id, s.id) : api.skillAssign(agent.id, s.id))
      setApplied((prev) => {
        const next = new Set(prev)
        if (on) next.delete(s.id)
        else next.add(s.id)
        return next
      })
    })

  return (
    <div className="flex flex-col gap-4 p-4">
      <div className="grid gap-1.5">
        <Label htmlFor="agent-name">Nom</Label>
        <Input id="agent-name" value={draft.name} onChange={(e) => set('name', e.target.value)} />
      </div>
      <div className="grid gap-1.5">
        <Label htmlFor="agent-role">Rôle</Label>
        <Input id="agent-role" value={draft.role} onChange={(e) => set('role', e.target.value)} placeholder="Product Owner, Développeur Rust, Reviewer Sécurité, QA…" />
      </div>
      <div className="grid gap-1.5">
        <Label htmlFor="agent-prompt">Prompt système</Label>
        <Textarea id="agent-prompt" rows={5} value={draft.system_prompt} onChange={(e) => set('system_prompt', e.target.value)} />
      </div>
      <div className="grid grid-cols-2 gap-3">
        <div className="grid gap-1.5">
          <Label>Fournisseur</Label>
          <SimpleSelect<LlmProvider> value={draft.provider} onChange={(v) => set('provider', v)} options={PROVIDERS} />
        </div>
        <div className="col-span-2 grid gap-1.5">
          <Label>Modèle</Label>
          <ModelPicker provider={draft.provider} value={draft.model} onChange={(m) => set('model', m)} />
        </div>
        <div className="grid gap-1.5">
          <Label htmlFor="agent-temp">Température</Label>
          <Input id="agent-temp" type="number" step="0.1" min="0" max="2" value={draft.temperature} onChange={(e) => set('temperature', Number(e.target.value))} />
        </div>
        <div className="grid gap-1.5">
          <Label htmlFor="agent-iter">Itérations max.</Label>
          <Input id="agent-iter" type="number" min="1" max="50" value={draft.max_iterations} onChange={(e) => set('max_iterations', Math.max(1, Number(e.target.value)))} />
        </div>
      </div>

      <Separator />
      <div className="grid gap-2">
        <Label>Compétences (skills)</Label>
        {skills.length === 0 && <p className="text-xs text-muted-foreground">Aucun skill approuvé. Créez-en dans l’onglet « Skills ».</p>}
        {skills.map((s) => {
          const own = s.agent_id === agent.id
          return (
            <label key={s.id} className="flex items-start gap-2 rounded-md border p-2 text-sm">
              <input
                type="checkbox"
                className="mt-1"
                checked={applied.has(s.id)}
                disabled={own}
                onChange={() => void toggleSkill(s)}
              />
              <span className="min-w-0">
                <span className="block truncate font-medium">{s.name}</span>
                <span className="block text-xs text-muted-foreground">{own ? 'Appris par cet agent' : s.description}</span>
              </span>
            </label>
          )
        })}
      </div>

      <Separator />
      <AgentTools agentId={agent.id} />
      <Separator />
      <AgentMemoryPanel agentId={agent.id} />

      {error && <p className="text-sm text-destructive">{error}</p>}
      <div className="flex flex-wrap items-center gap-2">
        <Button
          disabled={!dirty}
          onClick={() => void run(async () => { await api.agentUpdate({ ...draft, updated_at: new Date().toISOString() }); onChanged() })}
        >
          Enregistrer
        </Button>
        <AgentBench agent={draft} />
        <VersionHistory entityType="agent" entityId={agent.id} currentText={agentAsText(agent)} toText={(c) => agentAsText(JSON.parse(c))} onRestored={onChanged} />
        {onRemoveFromPipeline && (
          <Button variant="outline" onClick={onRemoveFromPipeline}>
            <Unlink className="size-4" /> Retirer du pipeline
          </Button>
        )}
        <Button variant="destructive" onClick={() => void run(async () => { await api.agentDelete(agent.id); onDeleted() })}>
          <Trash2 className="size-4" /> Supprimer
        </Button>
      </div>
    </div>
  )
}
