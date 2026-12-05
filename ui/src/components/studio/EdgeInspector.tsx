import { Trash2 } from 'lucide-react'
import { useState } from 'react'

import { PairConversation } from '@/components/canvas/ConversationInspector'
import { SimpleSelect } from '@/components/SimpleSelect'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Separator } from '@/components/ui/separator'
import { api, errorMessage } from '@/lib/api'
import type { Agent, EdgeKind, PipelineEdge } from '@/lib/types'
import { EDGE_KINDS } from '@/lib/ui'

type CondMode = 'always' | 'contains' | 'not_contains'
const COND_MODES: { value: CondMode; label: string }[] = [
  { value: 'always', label: 'Toujours' },
  { value: 'contains', label: 'Si la sortie contient…' },
  { value: 'not_contains', label: 'Si la sortie ne contient pas…' },
]

interface Props {
  edge: PipelineEdge
  agents: Agent[]
  onChanged: () => void
}

/** Détail d'une arête : type de relation, borne de la boucle de revue, conversation. */
export function EdgeInspector({ edge, agents, onChanged }: Props) {
  const [error, setError] = useState<string | null>(null)
  const name = (id: string) => agents.find((a) => a.id === id)?.name ?? '?'
  const hint = EDGE_KINDS.find((k) => k.value === edge.kind)?.hint
  // Condition du lien : « contains:texte » / « not_contains:texte » ; absente = toujours.
  const cond = edge.condition ?? ''
  const mode: CondMode = cond.startsWith('not_contains:') ? 'not_contains' : cond ? 'contains' : 'always'
  const condText = cond.replace(/^(not_contains|contains):/, '')

  // Pas de mise à jour d'arête côté backend : on la recrée (changer de type = nouvelle arête).
  const replace = async (kind: EdgeKind, maxIterations: number, condition: string | null = edge.condition ?? null) => {
    setError(null)
    try {
      await api.edgeDelete(edge.id)
      await api.edgeAdd(edge.pipeline_id, edge.from_agent_id, edge.to_agent_id, kind, maxIterations, kind === 'review' ? null : condition)
      onChanged()
    } catch (e) {
      setError(errorMessage(e))
    }
  }

  return (
    <div className="flex flex-col">
      <div className="flex flex-col gap-3 p-4">
        <div className="text-sm font-medium">
          {name(edge.from_agent_id)} → {name(edge.to_agent_id)}
        </div>
        <div className="grid gap-1.5">
          <Label>Type de relation</Label>
          <SimpleSelect<EdgeKind> value={edge.kind} onChange={(k) => void replace(k, edge.max_iterations)} options={EDGE_KINDS} />
          <p className="text-xs text-muted-foreground">{hint}</p>
        </div>
        {(edge.kind === 'review' || edge.kind === 'loop' || edge.kind === 'dialogue') && (
          <div className="grid gap-1.5">
            <Label htmlFor="edge-iter">{edge.kind === 'dialogue' ? 'Tours d’échange max.' : 'Itérations max. (garde-fou)'}</Label>
            <Input
              id="edge-iter"
              type="number"
              min={1}
              max={20}
              defaultValue={edge.max_iterations}
              onBlur={(e) => {
                const v = Math.max(1, Number(e.target.value))
                if (v !== edge.max_iterations) void replace(edge.kind, v)
              }}
            />
          </div>
        )}
        {(edge.kind === 'loop' || edge.kind === 'dialogue') && (
          <div className="grid gap-1.5">
            <Label htmlFor="edge-stop">Condition d’arrêt</Label>
            <Input
              id="edge-stop"
              key={cond}
              defaultValue={condText}
              placeholder={edge.kind === 'loop' ? 'Ex. : TESTS OK (défaut : APPROVED)' : 'Ex. : ACCORD (facultatif)'}
              onBlur={(e) => {
                const v = e.target.value.trim()
                if (v !== condText) void replace(edge.kind, edge.max_iterations, v ? `contains:${v}` : null)
              }}
            />
            <p className="text-xs text-muted-foreground">
              {edge.kind === 'loop'
                ? `${name(edge.to_agent_id)} traite le travail de ${name(edge.from_agent_id)} ; tant que sa réponse ne contient pas ce texte, ${name(edge.from_agent_id)} reprend son travail avec ce retour. Atteindre la limite de tours garde le dernier résultat (pas d’échec).`
                : `${name(edge.from_agent_id)} et ${name(edge.to_agent_id)} se répondent à tour de rôle jusqu’à ce qu’une réponse contienne ce texte (ou jusqu’à la limite). Demandez-leur de l’écrire quand ils sont d’accord.`}
            </p>
          </div>
        )}
        {edge.kind !== 'review' && edge.kind !== 'loop' && edge.kind !== 'dialogue' && (
          <div className="grid gap-1.5">
            <Label>Condition (branche)</Label>
            <SimpleSelect<CondMode>
              value={mode}
              onChange={(m) => void replace(edge.kind, edge.max_iterations, m === 'always' ? null : `${m}:${condText || 'OUI'}`)}
              options={COND_MODES}
            />
            {mode !== 'always' && (
              <Input
                key={cond}
                defaultValue={condText}
                placeholder="Texte recherché dans la sortie (sans tenir compte de la casse)"
                onBlur={(e) => {
                  const v = e.target.value.trim()
                  if (v && v !== condText) void replace(edge.kind, edge.max_iterations, `${mode}:${v}`)
                }}
              />
            )}
            <p className="text-xs text-muted-foreground">
              {mode === 'always'
                ? `${name(edge.to_agent_id)} s’exécute toujours après ${name(edge.from_agent_id)}.`
                : `${name(edge.to_agent_id)} ne s’exécute que si la sortie de ${name(edge.from_agent_id)} ${mode === 'contains' ? 'contient' : 'ne contient pas'} ce texte. Astuce : demandez à l’agent amont de terminer par un mot-clé (ex. VERDICT: URGENT).`}
            </p>
          </div>
        )}
        {error && <p className="text-sm text-destructive">{error}</p>}
        <Button
          variant="destructive"
          className="self-start"
          onClick={() => void api.edgeDelete(edge.id).then(onChanged).catch((e) => setError(errorMessage(e)))}
        >
          <Trash2 className="size-4" /> Supprimer le lien
        </Button>
      </div>
      <Separator />
      <div className="px-4 pt-3 text-xs font-medium tracking-wide text-muted-foreground uppercase">Conversation</div>
      <PairConversation pipelineId={edge.pipeline_id} a={edge.from_agent_id} b={edge.to_agent_id} agents={agents} />
    </div>
  )
}
