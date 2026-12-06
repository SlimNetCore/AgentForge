import { Trash2, Unlink } from 'lucide-react'
import { useEffect, useState } from 'react'

import { ConfirmDelete } from '@/components/ConfirmDelete'
import { SimpleSelect } from '@/components/SimpleSelect'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import { api, errorMessage } from '@/lib/api'
import { FALSE_MARK, NODE_KINDS, TRUE_MARK } from '@/lib/nodes'
import type { Agent, AgentOptions, NodeConfig, Pipeline } from '@/lib/types'

interface Props {
  agent: Agent
  options: AgentOptions
  onChanged: () => void
  onDeleted: () => void
  onRemoveFromPipeline?: () => void
  pipelineId?: string | null
}

const METHODS = ['GET', 'POST', 'PUT', 'PATCH', 'DELETE'].map((m) => ({ value: m, label: m }))
const RETRIES = [0, 1, 2, 3].map((n) => ({ value: String(n), label: n === 0 ? 'Aucune' : `${n} nouvelle${n > 1 ? 's' : ''} tentative${n > 1 ? 's' : ''}` }))

const VARIABLES = (
  <p className="text-xs text-muted-foreground">
    Variables : <code>{'{{sortie}}'}</code> (ce que rend le nœud précédent), <code>{'{{sortie.champ.sous_champ}}'}</code> (champ d’un JSON), <code>{'{{sortie:Nom de l’agent}}'}</code>, <code>{'{{tache}}'}</code> (la demande de départ), <code>{'{{entree}}'}</code> (tout).
  </p>
)

/** Éditeur d'un nœud non-IA : il remplace l'éditeur d'agent (pas de modèle, pas de prompt). */
export function NodeEditor({ agent, options, onChanged, onDeleted, onRemoveFromPipeline, pipelineId }: Props) {
  const [name, setName] = useState(agent.name)
  const [node, setNode] = useState<NodeConfig>(options.node as NodeConfig)
  const [retries, setRetries] = useState(options.retries)
  const [timeout, setTimeoutSecs] = useState(options.timeout_secs)
  const [error, setError] = useState<string | null>(null)
  const [saved, setSaved] = useState(false)
  const [pipelines, setPipelines] = useState<Pipeline[]>([])
  const isPipeline = node.kind === 'pipeline'
  useEffect(() => {
    if (isPipeline) void api.pipelineList().then((all) => setPipelines(all.filter((p) => p.id !== pipelineId))).catch(() => setPipelines([]))
  }, [isPipeline, pipelineId])
  useEffect(() => {
    setName(agent.name)
    setNode(options.node as NodeConfig)
    setRetries(options.retries)
    setTimeoutSecs(options.timeout_secs)
    // Seul un autre agent réinitialise la saisie : l'activité d'un collègue ailleurs ne doit pas l'effacer.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [agent.id])
  const meta = NODE_KINDS[node.kind]
  const dirty = name !== agent.name || JSON.stringify(node) !== JSON.stringify(options.node) || retries !== options.retries || timeout !== options.timeout_secs
  const edit = (patch: Partial<NodeConfig>) => {
    setSaved(false)
    setNode((n) => ({ ...n, ...patch }) as NodeConfig)
  }

  const save = async () => {
    setError(null)
    try {
      if (node.kind === 'pipeline' && !node.pipeline_id) throw 'Choisissez le pipeline à lancer.'
      if (name.trim() && name !== agent.name) await api.agentUpdate({ ...agent, name: name.trim(), updated_at: new Date().toISOString() })
      await api.agentOptionsSet(agent.id, { ...options, node, retries, timeout_secs: Math.max(0, Math.round(timeout) || 0) })
      setSaved(true)
      onChanged()
    } catch (e) {
      setError(errorMessage(e))
    }
  }

  return (
    <div className="flex flex-col gap-4 p-4" data-testid="node-editor">
      <div className="flex items-start gap-2 rounded-md border border-sky-500/40 bg-sky-500/5 p-2 text-xs">
        <meta.icon className="mt-0.5 size-4 shrink-0 text-sky-300" />
        <span>
          <span className="font-medium">Nœud « {meta.label} »</span> — sans modèle : ni jetons ni coût. {meta.hint}
        </span>
      </div>
      <div className="grid gap-1.5">
        <Label htmlFor="node-name">Nom</Label>
        <Input id="node-name" value={name} onChange={(e) => setName(e.target.value)} />
      </div>

      {node.kind === 'condition' && (
        <div className="grid gap-1.5">
          <Label htmlFor="node-rule">Règle</Label>
          <Input id="node-rule" className="font-mono text-xs" value={node.rule} onChange={(e) => edit({ rule: e.target.value })} />
          <p className="text-xs text-muted-foreground">
            Formes acceptées : <code>contains:texte</code>, <code>not_contains:texte</code>, <code>regex:motif</code>, <code>champ == valeur</code>, <code>champ != valeur</code>, <code>total &gt; 100</code> (aussi <code>&gt;=</code>, <code>&lt;</code>, <code>&lt;=</code>), ou <code>champ</code> seul (présent et non vide). Les champs se lisent dans le JSON rendu par le nœud précédent.
          </p>
          <p className="rounded-md border p-2 text-xs">
            Le nœud rend <code>{TRUE_MARK}</code> ou <code>{FALSE_MARK}</code>, suivi de la donnée reçue. Sur chaque lien sortant, cliquez le lien et mettez comme condition <code>{TRUE_MARK}</code> (branche « oui ») ou <code>{FALSE_MARK}</code> (branche « non »).
          </p>
        </div>
      )}

      {node.kind === 'transform' && (
        <div className="grid gap-1.5">
          <Label htmlFor="node-template">Gabarit</Label>
          <Textarea id="node-template" rows={7} className="font-mono text-xs" value={node.template} onChange={(e) => edit({ template: e.target.value })} />
          {VARIABLES}
        </div>
      )}

      {node.kind === 'http' && (
        <>
          <div className="grid grid-cols-[110px_1fr] gap-2">
            <div className="grid gap-1.5">
              <Label>Méthode</Label>
              <SimpleSelect value={node.method} onChange={(method) => edit({ method })} options={METHODS} />
            </div>
            <div className="grid gap-1.5">
              <Label htmlFor="node-url">Adresse</Label>
              <Input id="node-url" className="font-mono text-xs" value={node.url} onChange={(e) => edit({ url: e.target.value })} placeholder="https://api.exemple.com/tickets/{{sortie.id}}" />
            </div>
          </div>
          <div className="grid gap-1.5">
            <Label htmlFor="node-headers">En-têtes (un par ligne, « Nom: valeur »)</Label>
            <Textarea id="node-headers" rows={2} className="font-mono text-xs" value={node.headers} onChange={(e) => edit({ headers: e.target.value })} placeholder="Authorization: Bearer …" />
          </div>
          {node.method !== 'GET' && (
            <div className="grid gap-1.5">
              <Label htmlFor="node-body">Corps</Label>
              <Textarea id="node-body" rows={5} className="font-mono text-xs" value={node.body} onChange={(e) => edit({ body: e.target.value })} />
            </div>
          )}
          {VARIABLES}
          <p className="text-xs text-muted-foreground">Une réponse autre que 2xx fait échouer le nœud. Un corps JSON est envoyé en <code>application/json</code>. Les en-têtes sont enregistrés en clair avec le pipeline : évitez d’y coller un jeton sensible si vous exportez ce pipeline.</p>
        </>
      )}

      {node.kind === 'script' && (
        <div className="grid gap-1.5">
          <Label htmlFor="node-command">Commande</Label>
          <Textarea id="node-command" rows={3} className="font-mono text-xs" value={node.command} onChange={(e) => edit({ command: e.target.value })} placeholder="python scripts/nettoyer.py" />
          <p className="text-xs text-muted-foreground">
            La donnée reçue arrive sur l’entrée standard de la commande ; ce qu’elle écrit sur la sortie standard devient la sortie du nœud. Un code de retour non nul fait échouer le nœud. La commande s’exécute sur cette machine, dans le dossier de travail des Réglages, avec vos droits.
          </p>
        </div>
      )}

      {node.kind === 'pipeline' && (
        <>
          <div className="grid gap-1.5">
            <Label>Pipeline à lancer</Label>
            <SimpleSelect
              value={node.pipeline_id}
              onChange={(pipeline_id) => edit({ pipeline_id })}
              placeholder="Choisir un pipeline"
              options={pipelines.map((p) => ({ value: p.id, label: p.enabled ? p.name : `${p.name} (inactif)` }))}
            />
            {pipelines.length === 0 && <p className="text-xs text-muted-foreground">Aucun autre pipeline : créez d’abord celui à appeler.</p>}
            {node.pipeline_id && pipelines.length > 0 && !pipelines.some((p) => p.id === node.pipeline_id) && <p className="text-xs text-destructive">Le pipeline choisi n’existe plus.</p>}
          </div>
          <div className="grid gap-1.5">
            <Label htmlFor="node-subinput">Consigne passée au sous-pipeline (facultatif)</Label>
            <Textarea id="node-subinput" rows={4} className="font-mono text-xs" value={node.input} placeholder="Vide : la donnée reçue (sortie du nœud précédent, ou la demande de départ)" onChange={(e) => edit({ input: e.target.value })} />
            {VARIABLES}
          </div>
          <p className="rounded-md border p-2 text-xs text-muted-foreground">
            Le sous-pipeline tourne comme une exécution à part, visible dans le suivi avec sa propre trace, ses validations et son coût. Ce nœud attend sa fin : sa sortie est le résultat du sous-pipeline, son échec fait échouer ce nœud, et
            arrêter l’exécution parente l’arrête aussi. Un pipeline ne peut pas se relancer lui-même, même indirectement, et l’imbrication est limitée à 5 niveaux.
          </p>
        </>
      )}

      {node.kind === 'wait' && (
        <div className="grid gap-1.5">
          <Label htmlFor="node-seconds">Durée (secondes, 3600 au plus)</Label>
          <Input id="node-seconds" type="number" min={0} max={3600} value={node.seconds} onChange={(e) => edit({ seconds: Math.min(3600, Math.max(0, Math.round(Number(e.target.value)) || 0)) })} />
        </div>
      )}

      {(node.kind === 'http' || node.kind === 'script') && (
        <div className="grid grid-cols-2 gap-3">
          <div className="grid gap-1.5">
            <Label>En cas d’échec</Label>
            <SimpleSelect value={String(retries)} onChange={(v) => setRetries(Number(v))} options={RETRIES} />
          </div>
          <div className="grid gap-1.5">
            <Label htmlFor="node-timeout">Délai maximal (s, 0 = 120)</Label>
            <Input id="node-timeout" type="number" min={0} value={timeout} onChange={(e) => setTimeoutSecs(Number(e.target.value))} />
          </div>
        </div>
      )}

      {error && <p className="text-sm text-destructive">{error}</p>}
      {saved && !dirty && <p className="text-xs text-state-success">Enregistré.</p>}
      <div className="flex flex-wrap items-center gap-2">
        <Button disabled={!dirty} onClick={() => void save()}>
          Enregistrer
        </Button>
        {onRemoveFromPipeline && (
          <Button variant="outline" onClick={onRemoveFromPipeline}>
            <Unlink className="size-4" /> Retirer du pipeline
          </Button>
        )}
        <ConfirmDelete
          title={`Supprimer le nœud « ${agent.name} » ?`}
          description="Le nœud est retiré de tous les pipelines, avec ses liens. Cette action est définitive."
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
