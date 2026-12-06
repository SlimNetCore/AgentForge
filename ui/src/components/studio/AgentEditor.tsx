import { Trash2, Unlink } from 'lucide-react'
import { useCallback, useEffect, useRef, useState } from 'react'

import { SimpleSelect } from '@/components/SimpleSelect'
import { ModelPicker } from './ModelPicker'
import { ConfirmDelete } from '@/components/ConfirmDelete'
import { MultiSelect } from '@/components/MultiSelect'
import { AgentBench } from './AgentBench'
import { PromptEditor } from './PromptEditor'
import { AgentTools } from './AgentTools'
import { AgentConnections } from './AgentConnections'
import { AgentBehavior } from './AgentBehavior'
import { useAppStore } from '@/stores/app'
import { AgentMemoryPanel } from './AgentMemoryPanel'
import { NodeEditor } from './NodeEditor'
import { VersionHistory, agentAsText } from '@/components/VersionHistory'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Separator } from '@/components/ui/separator'
import { Switch } from '@/components/ui/switch'
import { api, errorMessage } from '@/lib/api'
import { PROVIDERS } from '@/lib/providers'
import { mergeFields } from '@/lib/merge'
import { isTeam } from '@/stores/session'
import type { Agent, AgentOptions, LlmProvider, Skill } from '@/lib/types'

/** Valeur enregistrée pour « sans limite » : l'agent enchaîne les appels d'outils tant qu'il n'a pas terminé. */
export const UNLIMITED_ITERATIONS = 1_000_000


interface Props {
  agent: Agent
  onChanged: () => void
  onDeleted: () => void
  onRemoveFromPipeline?: () => void
  /** Pipeline ouvert dans le studio : un nœud « sous-pipeline » ne peut pas le choisir. */
  pipelineId?: string | null
}

/** Éditeur de l'inspecteur : celui d'un nœud non-IA si l'élément en est un, sinon celui d'un agent. */
export function AgentEditor(props: Props) {
  const [options, setOptions] = useState<AgentOptions | null>(null)
  const { agent } = props
  const load = useCallback(() => api.agentOptionsGet(agent.id).then(setOptions).catch(() => setOptions(null)), [agent.id])
  useEffect(() => {
    setOptions(null)
    void load()
  }, [load])
  if (options?.node) {
    return (
      <NodeEditor
        {...props}
        options={options}
        onChanged={() => {
          void load()
          props.onChanged()
        }}
      />
    )
  }
  return <LlmAgentEditor {...props} />
}

/** Nom affiché des champs d'un agent, pour dire lesquels un collègue a modifiés. */
const FIELD_LABELS: Partial<Record<keyof Agent, string>> = { name: 'le nom', role: 'le rôle', system_prompt: 'les instructions', provider: 'le fournisseur', model: 'le modèle', temperature: 'la température', max_iterations: 'le nombre d’itérations' }

/** Refus d'enregistrement parce que l'agent a changé entre-temps (espace d'équipe). */
const isConflict = (message: string) => message.startsWith('Modifié entre-temps')

function LlmAgentEditor({ agent, onChanged, onDeleted, onRemoveFromPipeline, pipelineId }: Props) {
  const [draft, setDraft] = useState(agent)
  const [error, setError] = useState<string | null>(null)
  // Les outils proposés dépendent des connexions de l'agent : la liste est relue quand elles changent.
  const [toolsVersion, setToolsVersion] = useState(0)
  const allAgents = useAppStore((s) => s.agents)
  const [skills, setSkills] = useState<Skill[]>([])
  const [applied, setApplied] = useState<Set<string>>(new Set())

  // Espace d'équipe : champs que j'ai modifiés et qu'un collègue vient d'enregistrer autrement.
  const [theirs, setTheirs] = useState<{ fields: (keyof Agent)[]; by: string } | null>(null)
  const base = useRef(agent)
  const latestDraft = useRef(draft)
  latestDraft.current = draft
  useEffect(() => {
    const opened = base.current
    base.current = agent
    if (agent.id !== opened.id) {
      setDraft(agent)
      return setTheirs(null)
    }
    // Hors espace d'équipe, personne d'autre n'écrit : la version relue (restauration…) remplace le brouillon.
    if (!isTeam()) return setDraft(agent)
    // La version affichée vient de changer (mon enregistrement, ou celui d'un collègue) : ce que je n'ai pas
    // touché suit, ma saisie en cours reste.
    const { merged, conflicts } = mergeFields(opened, latestDraft.current, agent)
    setDraft(merged)
    // Le bandeau n'accuse un collègue que si c'est bien son enregistrement que j'affiche (pas le mien).
    const note = useAppStore.getState().changedBy[`agent:${agent.id}`]
    if (conflicts.length > 0 && note?.version === agent.version) setTheirs({ fields: conflicts, by: note.by })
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
  const unlimited = draft.max_iterations >= UNLIMITED_ITERATIONS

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
      <PromptEditor agent={draft} pipelineId={pipelineId} onChange={(v) => set('system_prompt', v)} />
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
          {unlimited ? (
            <Input id="agent-iter" value="Sans limite" disabled />
          ) : (
            <Input id="agent-iter" type="number" min="1" max="500" value={draft.max_iterations} onChange={(e) => set('max_iterations', Math.max(1, Number(e.target.value)))} />
          )}
          <label className="flex items-center gap-2 text-xs text-muted-foreground">
            <Switch checked={unlimited} onCheckedChange={(on) => set('max_iterations', on ? UNLIMITED_ITERATIONS : 10)} />
            Ne pas limiter
          </label>
        </div>
      </div>

      {unlimited && (
        <p className="text-xs text-state-waiting">
          Sans limite d’itérations, seuls le budget par exécution (Paramètres), la durée maximale par tentative (Comportement) ou le bouton « Arrêter » interrompent un agent qui tournerait en rond.
        </p>
      )}

      <Separator />
      <div className="grid gap-2">
        <Label>Compétences (skills)</Label>
        <MultiSelect
          options={skills.map((s) => ({
            value: s.id,
            label: s.name,
            description: s.description,
            locked: s.agent_id === agent.id ? 'Appris par cet agent : toujours actif' : undefined,
          }))}
          selected={[...applied]}
          onToggle={(id) => {
            const s = skills.find((x) => x.id === id)
            if (s) void toggleSkill(s)
          }}
          placeholder="Aucun skill — choisir…"
          noun="skill(s)"
          empty="Aucun skill approuvé. Créez-en dans l’onglet « Skills »."
        />
        <p className="text-xs text-muted-foreground">
          {applied.size + skills.filter((s) => s.agent_id === agent.id && !applied.has(s.id)).length} skill(s) actif(s) sur {skills.length}.
        </p>
      </div>

      <Separator />
      <AgentConnections agentId={agent.id} onChanged={() => setToolsVersion((v) => v + 1)} />
      <Separator />
      <AgentTools key={`${agent.id}:${toolsVersion}`} agentId={agent.id} />
      <Separator />
      <AgentBehavior agent={agent} agents={allAgents} toolsVersion={toolsVersion} />
      <Separator />
      <AgentMemoryPanel agentId={agent.id} />

      {theirs && (
        <div className="flex flex-wrap items-center gap-2 rounded-lg border border-state-waiting/40 bg-state-waiting/5 p-2 text-xs" data-testid="field-conflict" role="status">
          <span className="flex-1">
            {theirs.by} vient de modifier {theirs.fields.map((f) => FIELD_LABELS[f] ?? String(f)).join(', ')}, que vous modifiez aussi. Votre saisie est conservée : si vous enregistrez, elle remplacera la sienne.
          </span>
          <Button size="sm" variant="outline" onClick={() => setTheirs(null)}>
            Garder ma version
          </Button>
          <Button
            size="sm"
            variant="outline"
            onClick={() => {
              setDraft((d) => ({ ...d, ...Object.fromEntries(theirs.fields.map((f) => [f, agent[f]])) }))
              setTheirs(null)
            }}
          >
            Prendre la sienne
          </Button>
        </div>
      )}
      {error && <p className="text-sm text-destructive">{error}</p>}
      {error && isConflict(error) && (
        <div className="flex flex-wrap items-center gap-2 rounded-lg border border-state-waiting/40 bg-state-waiting/5 p-2 text-xs" data-testid="save-conflict">
          <span className="flex-1">Votre saisie est conservée. Rechargez pour voir la version de l’autre personne, ou enregistrez la vôtre par-dessus.</span>
          <Button size="sm" variant="outline" onClick={() => void run(async () => { setDraft(await api.agentGet(agent.id)); onChanged() })}>
            Recharger
          </Button>
          <Button
            size="sm"
            onClick={() =>
              void run(async () => {
                // On repart de la version actuelle : l'écrasement est alors un choix, plus un accident.
                const latest = await api.agentGet(agent.id)
                await api.agentUpdate({ ...mergeFields(base.current, draft, latest).merged, updated_at: new Date().toISOString() })
                onChanged()
              })
            }
          >
            Enregistrer quand même
          </Button>
        </div>
      )}
      <div className="flex flex-wrap items-center gap-2">
        <Button
          disabled={!dirty}
          onClick={() =>
            void run(async () => {
              let mine = draft
              if (isTeam()) {
                // On enregistre par-dessus la version du serveur à l'instant : seuls mes champs modifiés s'y posent.
                const latest = await api.agentGet(agent.id)
                mine = mergeFields(base.current, draft, latest).merged
              }
              await api.agentUpdate({ ...mine, updated_at: new Date().toISOString() })
              setTheirs(null)
              onChanged()
            })
          }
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
        <ConfirmDelete
          title={`Supprimer l’agent « ${agent.name} » ?`}
          description="L’agent est retiré de tous les pipelines, avec ses liens, sa mémoire, ses skills appris et ses réglages. La trace de ses exécutions passées est conservée. Cette action est définitive."
          onConfirm={async () => {
            await api.agentDelete(agent.id)
            onDeleted()
          }}
          trigger={
            <>
              <Trash2 className="size-4" /> Supprimer
            </>
          }
          variant="destructive"
          size="default"
        />
      </div>
    </div>
  )
}
