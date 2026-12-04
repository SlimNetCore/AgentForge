import { Download, FolderInput, Play, Plus, Trash2 } from 'lucide-react'
import { useCallback, useEffect, useMemo, useState } from 'react'

import { MessageList } from '@/components/canvas/ConversationInspector'
import { PipelineCanvas, type Selection } from '@/components/canvas/PipelineCanvas'
import { SimpleSelect } from '@/components/SimpleSelect'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { Textarea } from '@/components/ui/textarea'
import { api, errorMessage } from '@/lib/api'
import type { Agent, EdgeKind, PipelineDetail } from '@/lib/types'
import { useAppStore } from '@/stores/app'
import { useLiveStore } from '@/stores/live'

import { AgentEditor } from './AgentEditor'
import { ActivityFeed } from './ActivityFeed'
import { ExportDialog } from './ExportDialog'
import { ImportDialog } from './ImportDialog'
import { TemplatesDialog } from './TemplatesDialog'
import { EvalDialog } from './EvalDialog'
import { ParamFields, ParamsDialog, TriggerDialog, composeInput, loadParams, type PipelineParam } from './PipelineSettings'
import { VersionHistory } from '@/components/VersionHistory'
import { edgeLabel } from '@/lib/ui'
import type { PipelineEdge } from '@/lib/types'
import { EdgeInspector } from './EdgeInspector'

function newAgent(n: number): Agent {
  const now = new Date().toISOString()
  return {
    id: crypto.randomUUID(),
    name: `Agent ${n}`,
    role: 'Développeur',
    system_prompt: 'Tu es un agent logiciel autonome. Réponds de façon concise et précise.',
    provider: 'ollama',
    model: 'qwen2.5-coder',
    temperature: 0.2,
    max_iterations: 8,
    pos_x: 80 + (n % 4) * 240,
    pos_y: 80 + Math.floor(n / 4) * 160,
    created_at: now,
    updated_at: now,
  }
}

export function PipelineStudio() {
  const { agents, pipelines, pipelineId, setPipelineId, refreshAgents, refreshPipelines } = useAppStore()
  const resetLive = useLiveStore((s) => s.reset)
  const liveMessages = useLiveStore((s) => s.messages)

  const [detail, setDetail] = useState<PipelineDetail | null>(null)
  const [selection, setSelection] = useState<Selection>(null)
  const [live, setLive] = useState(true)
  const [error, setError] = useState<string | null>(null)
  const [newPipeline, setNewPipeline] = useState(false)
  const [pName, setPName] = useState('')
  const [pDesc, setPDesc] = useState('')
  const [runOpen, setRunOpen] = useState(false)
  const [runTitle, setRunTitle] = useState('')
  const [runInput, setRunInput] = useState('')
  const [adding, setAdding] = useState('')
  const [exportOpen, setExportOpen] = useState(false)
  const [importOpen, setImportOpen] = useState(false)
  const [params, setParams] = useState<PipelineParam[]>([])
  const [values, setValues] = useState<Record<string, string>>({})
  // Formulaire de lancement : paramètres du pipeline, pré-remplis avec leurs valeurs par défaut.
  useEffect(() => {
    if (!runOpen || !pipelineId) return
    void loadParams(pipelineId).then((ps) => {
      setParams(ps)
      setValues(Object.fromEntries(ps.map((p) => [p.key, p.default ?? ''])))
    })
  }, [runOpen, pipelineId])
  const liveSteps = useLiveStore((s) => s.steps)

  const reload = useCallback(async () => {
    if (!pipelineId) return setDetail(null)
    setDetail(await api.pipelineDetail(pipelineId))
  }, [pipelineId])
  useEffect(() => {
    setSelection(null)
    void reload().catch((e) => setError(errorMessage(e)))
  }, [reload])

  const guard = async (fn: () => Promise<unknown>) => {
    setError(null)
    try {
      await fn()
    } catch (e) {
      setError(errorMessage(e))
    }
  }

  const inPipeline = useMemo(() => {
    const ids = new Set(detail?.agent_ids ?? [])
    return agents.filter((a) => ids.has(a.id))
  }, [agents, detail])
  const available = agents.filter((a) => !detail?.agent_ids.includes(a.id))
  const edges = detail?.edges ?? []

  // Texte comparable de la structure d'un pipeline (historique des versions).
  const pipelineAsText = (name: string, description: string, agentIds: string[], es: PipelineEdge[]) => {
    const n = (id: string) => agents.find((a) => a.id === id)?.name ?? '(agent supprimé)'
    const members = [...agentIds].map(n).sort().map((x) => `- ${x}`)
    const links = es.map((e) => `- ${n(e.from_agent_id)} → ${n(e.to_agent_id)} : ${edgeLabel(e.kind)}${e.kind === 'review' ? ` (max ${e.max_iterations})` : ''}`).sort()
    return `Nom : ${name}\nDescription : ${description}\n\nAgents\n${members.join('\n')}\n\nLiens\n${links.join('\n')}`
  }

  const selAgent = selection?.type === 'agent' ? agents.find((a) => a.id === selection.id) : undefined
  const selEdge = selection?.type === 'edge' ? edges.find((e) => e.id === selection.id) : undefined

  const connect = (from: string, to: string) =>
    guard(async () => {
      if (!pipelineId) return
      const kind: EdgeKind = 'delegation'
      await api.edgeAdd(pipelineId, from, to, kind, 3)
      await reload()
    })

  const createAgent = () =>
    guard(async () => {
      if (!pipelineId) return
      const a = await api.agentCreate(newAgent(agents.length))
      await api.pipelineAgentAdd(pipelineId, a.id)
      await refreshAgents()
      await reload()
      setSelection({ type: 'agent', id: a.id })
    })

  const addExisting = (agentId: string) =>
    guard(async () => {
      if (!pipelineId) return
      await api.pipelineAgentAdd(pipelineId, agentId)
      setAdding('')
      await reload()
    })

  const move = (id: string, x: number, y: number) => {
    const a = agents.find((ag) => ag.id === id)
    if (!a || (a.pos_x === x && a.pos_y === y)) return
    void guard(async () => {
      await api.agentUpdate({ ...a, pos_x: x, pos_y: y })
      await refreshAgents()
    })
  }

  const createPipeline = () =>
    guard(async () => {
      const p = await api.pipelineCreate(pName.trim(), pDesc.trim())
      setNewPipeline(false)
      setPName('')
      setPDesc('')
      await refreshPipelines()
      setPipelineId(p.id)
    })

  const run = () =>
    guard(async () => {
      if (!pipelineId) return
      resetLive()
      await api.pipelineRun(pipelineId, runTitle.trim() || 'Exécution manuelle', composeInput(runInput, params, values))
      setRunOpen(false)
      setLive(true)
    })

  const pipeline = detail?.pipeline

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex flex-wrap items-center gap-3 border-b p-3">
        <div className="w-60">
          <SimpleSelect
            value={pipelineId}
            onChange={setPipelineId}
            placeholder="Choisir un pipeline"
            options={pipelines.map((p) => ({ value: p.id, label: p.name }))}
          />
        </div>
        <Button variant="outline" size="sm" onClick={() => setNewPipeline(true)}>
          <Plus className="size-3.5" /> Pipeline
        </Button>
        <Button variant="outline" size="sm" onClick={() => setImportOpen(true)}>
          <FolderInput className="size-3.5" /> Importer
        </Button>
        <TemplatesDialog onCreated={setPipelineId} />
        {pipeline && (
          <>
            <label className="flex items-center gap-2 text-sm">
              <Switch
                checked={pipeline.enabled}
                onCheckedChange={(enabled) =>
                  void guard(async () => {
                    await api.pipelineUpdate({ ...pipeline, enabled })
                    await Promise.all([refreshPipelines(), reload()])
                  })
                }
              />
              Actif
            </label>
            <label className="flex items-center gap-2 text-sm">
              <Switch checked={live} onCheckedChange={setLive} />
              Supervision live
            </label>
            <div className="ml-auto flex gap-2">
              <EvalDialog pipeline={pipeline} />
              <ParamsDialog pipeline={pipeline} onSaved={() => undefined} />
              <TriggerDialog pipeline={pipeline} onSaved={() => void Promise.all([refreshPipelines(), reload()])} />
              <VersionHistory
                entityType="pipeline"
                entityId={pipeline.id}
                currentText={pipelineAsText(pipeline.name, pipeline.description, detail?.agent_ids ?? [], edges)}
                toText={(c) => {
                  const s = JSON.parse(c) as { pipeline: { name: string; description: string }; agent_ids: string[]; edges: PipelineEdge[] }
                  return pipelineAsText(s.pipeline.name, s.pipeline.description, s.agent_ids, s.edges)
                }}
                onSnapshot={() => api.pipelineSnapshot(pipeline.id, '')}
                onRestored={() => void Promise.all([refreshPipelines(), reload()])}
              />
              <Button size="sm" variant="outline" onClick={() => setExportOpen(true)}>
                <Download className="size-3.5" /> Exporter
              </Button>
              <Button size="sm" onClick={() => setRunOpen(true)} disabled={inPipeline.length === 0}>
                <Play className="size-3.5" /> Lancer
              </Button>
              <Button
                size="sm"
                variant="ghost"
                title="Supprimer le pipeline"
                onClick={() =>
                  void guard(async () => {
                    await api.pipelineDelete(pipeline.id)
                    await refreshPipelines()
                  })
                }
              >
                <Trash2 className="size-3.5" />
              </Button>
            </div>
          </>
        )}
      </div>
      {error && <p className="border-b bg-destructive/10 px-3 py-1.5 text-sm text-destructive">{error}</p>}

      {!pipeline ? (
        <div className="flex flex-1 items-center justify-center text-sm text-muted-foreground">
          Créez un pipeline pour commencer à dessiner votre équipe d’agents.
        </div>
      ) : (
        <div className="grid min-h-0 flex-1 grid-cols-[220px_1fr_380px]">
          <aside className="flex min-h-0 flex-col gap-2 overflow-y-auto border-r p-3">
            <div className="text-xs font-medium tracking-wide text-muted-foreground uppercase">Agents ({inPipeline.length})</div>
            {inPipeline.map((a) => (
              <button
                key={a.id}
                type="button"
                onClick={() => setSelection({ type: 'agent', id: a.id })}
                className={`rounded-lg border p-2 text-left text-sm hover:bg-accent ${selAgent?.id === a.id ? 'bg-accent' : ''}`}
              >
                <div className="truncate font-medium">{a.name}</div>
                <div className="truncate text-xs text-muted-foreground">{a.role}</div>
              </button>
            ))}
            <Button size="sm" variant="outline" onClick={() => void createAgent()}>
              <Plus className="size-3.5" /> Nouvel agent
            </Button>
            {available.length > 0 && (
              <div className="grid gap-1.5">
                <Label className="text-xs">Ajouter un agent existant</Label>
                <SimpleSelect
                  value={adding || null}
                  onChange={(id) => void addExisting(id)}
                  placeholder="Choisir…"
                  options={available.map((a) => ({ value: a.id, label: a.name }))}
                />
              </div>
            )}
            <p className="mt-2 text-xs text-muted-foreground">Tirez d’un point de connexion à un autre pour créer un lien. Cliquez un lien pour changer son type.</p>
          </aside>

          <div className="min-h-0 min-w-0">
            <PipelineCanvas
              agents={inPipeline}
              edges={edges}
              selection={selection}
              onSelect={setSelection}
              onConnect={(f, t) => void connect(f, t)}
              onMove={move}
              live={live}
            />
          </div>

          <aside className="min-h-0 overflow-y-auto border-l">
            <Tabs defaultValue="inspect" className="gap-0">
              <TabsList className="m-3">
                <TabsTrigger value="inspect">Inspecteur</TabsTrigger>
                <TabsTrigger value="activity">Activité ({liveSteps.length})</TabsTrigger>
                <TabsTrigger value="feed">Échanges ({liveMessages.length})</TabsTrigger>
              </TabsList>
              <TabsContent value="inspect">
                {selAgent ? (
                  <AgentEditor
                    key={selAgent.id}
                    agent={selAgent}
                    onChanged={() => void refreshAgents()}
                    onDeleted={() => {
                      setSelection(null)
                      void Promise.all([refreshAgents(), reload()])
                    }}
                    onRemoveFromPipeline={() =>
                      void guard(async () => {
                        await api.pipelineAgentRemove(pipeline.id, selAgent.id)
                        setSelection(null)
                        await reload()
                      })
                    }
                  />
                ) : selEdge ? (
                  <EdgeInspector key={selEdge.id} edge={selEdge} agents={agents} onChanged={() => { setSelection(null); void reload() }} />
                ) : (
                  <p className="p-4 text-sm text-muted-foreground">Sélectionnez un agent ou un lien dans le canevas.</p>
                )}
              </TabsContent>
              <TabsContent value="activity">
                <ActivityFeed agents={agents} />
              </TabsContent>
              <TabsContent value="feed">
                <MessageList messages={[...liveMessages].reverse()} agents={agents} empty="Aucun échange. Lancez le pipeline pour voir les messages en direct." />
              </TabsContent>
            </Tabs>
          </aside>
        </div>
      )}

      <ImportDialog open={importOpen} onOpenChange={setImportOpen} />
      <ExportDialog open={exportOpen} onOpenChange={setExportOpen} initialPipelineId={pipelineId} />

      <Dialog open={newPipeline} onOpenChange={setNewPipeline}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Nouveau pipeline</DialogTitle>
          </DialogHeader>
          <div className="grid gap-3">
            <div className="grid gap-1.5">
              <Label htmlFor="p-name">Nom</Label>
              <Input id="p-name" value={pName} onChange={(e) => setPName(e.target.value)} />
            </div>
            <div className="grid gap-1.5">
              <Label htmlFor="p-desc">Description</Label>
              <Textarea id="p-desc" value={pDesc} onChange={(e) => setPDesc(e.target.value)} />
            </div>
          </div>
          <DialogFooter>
            <Button disabled={!pName.trim()} onClick={() => void createPipeline()}>
              Créer
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={runOpen} onOpenChange={setRunOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Lancer « {pipeline?.name} »</DialogTitle>
          </DialogHeader>
          <div className="grid gap-3">
            <div className="grid gap-1.5">
              <Label htmlFor="r-title">Titre de la tâche</Label>
              <Input id="r-title" value={runTitle} onChange={(e) => setRunTitle(e.target.value)} placeholder="PROJ-123 : ajouter l’export CSV" />
            </div>
            <div className="grid gap-1.5">
              <Label htmlFor="r-input">Entrée (ticket, besoin…)</Label>
              <Textarea id="r-input" rows={6} value={runInput} onChange={(e) => setRunInput(e.target.value)} />
            </div>
            <ParamFields params={params} values={values} onChange={setValues} />
          </div>
          <DialogFooter>
            <Button disabled={(!runInput.trim() && params.length === 0) || params.some((p) => p.required && !(values[p.key] ?? '').trim())} onClick={() => void run()}>
              <Play className="size-4" /> Exécuter
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  )
}
