import { preflight, type PreflightIssue } from '@/lib/preflight'
import { Download, FolderInput, LayoutGrid, PanelLeftClose, PanelLeftOpen, PanelRightClose, PanelRightOpen, Play, Plus, Rewind } from 'lucide-react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'

import { MessageList } from '@/components/canvas/ConversationInspector'
import { AgentConsole } from '@/components/canvas/AgentConsole'
import { ORCHESTRATOR_ID, orchestratorAgent } from '@/lib/orchestrator'
import { PipelineCanvas, type NodeMove, type Selection } from '@/components/canvas/PipelineCanvas'
import type { NodeAdvice } from '@/components/canvas/AgentNode'
import { analyzePipeline } from '@/lib/advisor'
import { copiedNode, copyNode, EMPTY_DECO, loadDeco, pasteNode, saveDeco, type CanvasDeco } from '@/lib/canvasDeco'
import { SimpleSelect } from '@/components/SimpleSelect'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { Textarea } from '@/components/ui/textarea'
import { api, errorMessage } from '@/lib/api'
import type { Agent, EdgeKind, HumanRequest, PendingApproval, PipelineDetail } from '@/lib/types'
import { HumanPanel } from '@/components/dashboard/HumanPanel'
import { ApprovalPanel } from '@/components/dashboard/RunControls'
import { useAppStore } from '@/stores/app'
import { announce } from '@/stores/presence'
import { PresenceBar } from '@/components/team/PresenceBar'
import { useDebugStore } from '@/stores/debug'
import { useLiveStore } from '@/stores/live'
import { useReplayStore } from '@/stores/replay'
import { usePrefs } from '@/stores/prefs'

import { AgentEditor } from './AgentEditor'
import { ActivityFeed } from './ActivityFeed'
import { GuardrailsDialog } from './GuardrailsDialog'
import { useCan, useSession } from '@/stores/session'
import { AccessDialog } from './AccessDialog'
import { SharedMemoryDialog } from './SharedMemoryDialog'
import { ReplayBar } from './ReplayBar'
import { ExportDialog } from './ExportDialog'
import { ImportDialog } from './ImportDialog'
import { LibraryDialog } from './LibraryDialog'
import { TemplatesDialog } from './TemplatesDialog'
import { DeletePipeline } from './DeletePipeline'
import { ConfirmDelete } from '@/components/ConfirmDelete'
import { AdvisorDialog, gather, OPEN_ADVISOR } from './AdvisorDialog'
import { EvalDialog } from './EvalDialog'
import { ModelAllDialog } from './ModelAllDialog'
import { ModeDialog, ParamFields, ParamsDialog, TriggerDialog, composeInput, loadParams, type PipelineParam } from './PipelineSettings'
import { VersionHistory } from '@/components/VersionHistory'
import { NODE_KINDS, type NodeKind } from '@/lib/nodes'
import { snapshotAsText } from '@/lib/pipelineVersion'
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

/** Panneau réduit : une bande étroite avec son nom, qui le rouvre d'un clic. */
function PanelRail({ side, label, onExpand }: { side: 'left' | 'right'; label: string; onExpand: () => void }) {
  const Icon = side === 'left' ? PanelLeftOpen : PanelRightOpen
  return (
    <button
      type="button"
      onClick={onExpand}
      title="Épingler ce panneau"
      aria-label={`Afficher le panneau ${label}`}
      aria-expanded={false}
      className={`flex min-h-0 flex-col items-center gap-3 overflow-hidden py-3 text-xs text-muted-foreground hover:bg-accent hover:text-foreground ${side === 'left' ? 'border-r' : 'border-l'}`}
    >
      <Icon className="size-4 shrink-0" />
      <span className="whitespace-nowrap [writing-mode:vertical-rl]">{label}</span>
    </button>
  )
}

export function PipelineStudio() {
  // Réserver un pipeline à certains membres : administrateurs d'un espace d'équipe.
  const team = useSession((s) => s.serverUrl !== null)
  const isAdmin = useCan('admin')
  const adminTeam = team && isAdmin
  const leftCollapsed = usePrefs((p) => p.collapsed.studioLeft)
  const rightCollapsed = usePrefs((p) => p.collapsed.studioRight)
  const togglePanel = usePrefs((p) => p.togglePanel)
  const { agents, pipelines, pipelineId, setPipelineId, refreshAgents, refreshPipelines } = useAppStore()
  const resetLive = useLiveStore((s) => s.reset)
  const liveMessages = useLiveStore((s) => s.messages)

  const [detail, setDetail] = useState<PipelineDetail | null>(null)
  const [selection, setSelection] = useState<Selection>(null)
  const [live, setLive] = useState(true)
  // Rejeu d'une exécution passée sur le canevas : il emprunte l'affichage du direct.
  const replaying = useReplayStore((st) => st.active)
  const startReplay = useReplayStore((st) => st.start)
  const stopReplay = useReplayStore((st) => st.stop)
  const replayHasOrchestrator = useLiveStore((st) => replaying && st.nodeStatus[ORCHESTRATOR_ID] !== undefined)
  const showLive = live || replaying
  const [error, setError] = useState<string | null>(null)
  const [newPipeline, setNewPipeline] = useState(false)
  const [pName, setPName] = useState('')
  const [pDesc, setPDesc] = useState('')
  const [runOpen, setRunOpen] = useState(false)
  const [runTitle, setRunTitle] = useState('')
  const [stepMode, setStepMode] = useState(false)
  const loadBreakpoints = useDebugStore((st) => st.load)
  const breakpointCount = useDebugStore((st) => (pipelineId ? (st.breakpoints[pipelineId] ?? []).length : 0))
  useEffect(() => {
    if (pipelineId) void loadBreakpoints(pipelineId)
  }, [pipelineId, loadBreakpoints])
  const [runInput, setRunInput] = useState('')
  const [adding, setAdding] = useState('')
  const [exportOpen, setExportOpen] = useState(false)
  const [importOpen, setImportOpen] = useState(false)
  const [layoutVersion, setLayoutVersion] = useState(0)
  const focusAgentId = useAppStore((s) => s.focusAgentId)
  const focusAgent = useAppStore((s) => s.focusAgent)
  // Agent demandé depuis la palette de commandes : on ouvre son éditeur.
  useEffect(() => {
    if (!focusAgentId) return
    setSelection({ type: 'agent', id: focusAgentId })
    focusAgent(null)
  }, [focusAgentId, focusAgent])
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
  const [issues, setIssues] = useState<PreflightIssue[]>([])
  // Contrôle avant lancement : clés, modèles, outils d'écriture, liens.
  useEffect(() => {
    if (!runOpen || !pipelineId) return
    let cancelled = false
    void api.settingsGet<{ mode?: 'graph' | 'harness' }>(`pipeline_mode:${pipelineId}`).then(async (m) => {
      const found = await preflight(inPipeline, edges, m?.mode === 'harness' ? 'harness' : 'graph')
      if (!cancelled) setIssues(found)
    })
    return () => {
      cancelled = true
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [runOpen, pipelineId])
  const liveSteps = useLiveStore((s) => s.steps)
  const consoles = useLiveStore((s) => s.consoles)
  const closeConsole = useLiveStore((s) => s.closeConsole)
  const raiseConsole = useLiveStore((s) => s.raiseConsole)
  // Demandes d'accord en attente pour les exécutions suivies ici (actions sensibles, questions, validations).
  const approvalTick = useLiveStore((s) => s.approvalTick)
  const liveNodeTask = useLiveStore((s) => s.nodeTask)
  // L'orchestrateur n'est montré que pour une exécution en cours de ce pipeline.
  const orchTask = useLiveStore((s) => s.nodeTask[ORCHESTRATOR_ID])
  const taskStatus = useLiveStore((s) => s.taskStatus)
  const finishedCount = useLiveStore((s) => s.finishedCount)
  const [orchestratorActive, setOrchestratorActive] = useState(false)
  useEffect(() => {
    if (!orchTask || !pipelineId || taskStatus[orchTask]) return setOrchestratorActive(false)
    let cancelled = false
    void api.taskList(100).then((all) => {
      const t = all.find((x) => x.id === orchTask)
      if (!cancelled) setOrchestratorActive(!!t && t.pipeline_id === pipelineId && (t.status === 'running' || t.status === 'pending'))
    })
    return () => {
      cancelled = true
    }
  }, [orchTask, pipelineId, taskStatus, finishedCount])
  const [waitingHuman, setWaitingHuman] = useState<HumanRequest[]>([])
  const [waitingApprovals, setWaitingApprovals] = useState<PendingApproval[]>([])
  const loadWaiting = useCallback(() => {
    const tasks = new Set(Object.values(liveNodeTask))
    void api.humanPending().then((all) => setWaitingHuman(all.filter((r) => tasks.has(r.task_id))))
    void api.approvalsPending().then((all) => setWaitingApprovals(all.filter((a) => tasks.has(a.task_id))))
  }, [liveNodeTask])
  useEffect(loadWaiting, [loadWaiting, approvalTick])

  const reload = useCallback(async () => {
    if (!pipelineId) return setDetail(null)
    const next = await api.pipelineDetail(pipelineId)
    setDetail((prev) => (JSON.stringify(prev) === JSON.stringify(next) ? prev : next))
  }, [pipelineId])
  useEffect(() => {
    setSelection(null)
    void reload().catch((e) => setError(errorMessage(e)))
  }, [reload])
  // Espace d'équipe : un collègue a modifié un agent, un pipeline ou ses liens — le canevas suit sans recharger.
  const teamChanges = useAppStore((s) => (s.changeTick.agent ?? 0) + (s.changeTick.pipeline ?? 0) + (s.changeTick.other ?? 0))
  const settingChanges = useAppStore((s) => s.changeTick.setting ?? 0)
  useEffect(() => {
    if (teamChanges > 0) void reload().catch(() => undefined)
  }, [teamChanges, reload])
  // …et les collègues voient l'élément que j'ai ouvert.
  useEffect(() => {
    announce({ selected: selection ? `${selection.type}:${selection.id}` : null })
    return () => announce({ selected: null })
  }, [selection])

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
  const loadCurrentSnapshot = useCallback(() => (pipelineId ? api.pipelineCurrentSnapshot(pipelineId) : Promise.resolve('{}')), [pipelineId])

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

  /** Crée un nœud non-IA : un « agent » sans modèle, dont les options portent la configuration du nœud. */
  const createNode = (kind: NodeKind) =>
    guard(async () => {
      if (!pipelineId) return
      const meta = NODE_KINDS[kind]
      const taken = new Set(agents.map((x) => x.name))
      let name = meta.label
      for (let i = 2; taken.has(name); i++) name = `${meta.label} ${i}`
      const a = await api.agentCreate({ ...newAgent(agents.length), name, role: `Nœud : ${meta.label.toLowerCase()}`, system_prompt: '' })
      await api.agentOptionsSet(a.id, { delegates: [], ask_user: false, confirm_tools: [], retries: 0, timeout_secs: 0, light_model: null, node: meta.initial })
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

  // ---- Habillage du canevas (notes, groupes) et historique annuler / rétablir.
  // L'historique couvre la mise en page : déplacements, disposition automatique, notes et groupes.
  type Snapshot = { deco?: CanvasDeco; positions?: NodeMove[] }
  const [deco, setDeco] = useState<CanvasDeco>(EMPTY_DECO)
  const history = useRef<{ undo: { before: Snapshot; after: Snapshot }[]; redo: { before: Snapshot; after: Snapshot }[] }>({ undo: [], redo: [] })
  const [historyTick, setHistoryTick] = useState(0)
  void historyTick
  useEffect(() => {
    history.current = { undo: [], redo: [] }
    setHistoryTick((n) => n + 1)
    setDeco(EMPTY_DECO)
    if (!pipelineId) return
    let cancelled = false
    void loadDeco(pipelineId).then((d) => !cancelled && setDeco(d))
    return () => {
      cancelled = true
    }
  }, [pipelineId])
  // Notes et groupes posés par un collègue.
  useEffect(() => {
    if (settingChanges === 0 || !pipelineId) return
    let cancelled = false
    void loadDeco(pipelineId).then((d) => !cancelled && setDeco(d))
    return () => {
      cancelled = true
    }
  }, [settingChanges, pipelineId])

  const applySnapshot = async (snap: Snapshot) => {
    if (!pipelineId) return
    if (snap.deco) {
      setDeco(snap.deco)
      await saveDeco(pipelineId, snap.deco)
    }
    if (snap.positions?.length) {
      const current = useAppStore.getState().agents
      for (const m of snap.positions) {
        const a = current.find((ag) => ag.id === m.id)
        if (a && (a.pos_x !== m.x || a.pos_y !== m.y)) await api.agentMove(a.id, m.x, m.y)
      }
      await refreshAgents()
    }
  }
  /** Applique un changement de mise en page et le rend annulable. */
  const commit = (before: Snapshot, after: Snapshot) =>
    guard(async () => {
      history.current.undo = [...history.current.undo.slice(-49), { before, after }]
      history.current.redo = []
      setHistoryTick((n) => n + 1)
      await applySnapshot(after)
    })
  const undo = () => {
    const entry = history.current.undo.pop()
    if (!entry) return
    history.current.redo.push(entry)
    setHistoryTick((n) => n + 1)
    void guard(() => applySnapshot(entry.before))
  }
  const redo = () => {
    const entry = history.current.redo.pop()
    if (!entry) return
    history.current.undo.push(entry)
    setHistoryTick((n) => n + 1)
    void guard(() => applySnapshot(entry.after))
  }
  const positionsOf = (ids: string[]): NodeMove[] => agents.filter((a) => ids.includes(a.id)).map((a) => ({ id: a.id, x: a.pos_x, y: a.pos_y }))

  const move = (id: string, x: number, y: number) => {
    const a = agents.find((ag) => ag.id === id)
    if (!a || (a.pos_x === x && a.pos_y === y)) return
    void commit({ positions: [{ id, x: a.pos_x, y: a.pos_y }] }, { positions: [{ id, x, y }] })
  }
  const moveMany = (moves: NodeMove[], next: CanvasDeco) => void commit({ deco, positions: positionsOf(moves.map((m) => m.id)) }, { deco: next, positions: moves })
  const changeDeco = (next: CanvasDeco) => void commit({ deco }, { deco: next })

  // ---- Remarques du conseiller, signalées sur chaque nœud (analyse locale, sans appel aux fournisseurs).
  const [advice, setAdvice] = useState<Record<string, NodeAdvice>>({})
  const openAdvisor = useCallback(() => window.dispatchEvent(new Event(OPEN_ADVISOR)), [])
  useEffect(() => {
    if (!detail) return setAdvice({})
    let cancelled = false
    const t = window.setTimeout(() => {
      void gather(agents, detail, false)
        .then((input) => {
          if (cancelled) return
          const out: Record<string, NodeAdvice> = {}
          for (const a of analyzePipeline(input).advice) {
            if (!a.agentId || a.level === 'low') continue
            const entry = (out[a.agentId] ??= { titles: [], high: false })
            entry.titles.push(a.title)
            entry.high ||= a.level === 'high'
          }
          setAdvice(out)
        })
        .catch(() => !cancelled && setAdvice({}))
    }, 500)
    return () => {
      cancelled = true
      window.clearTimeout(t)
    }
  }, [agents, detail, selection])

  // ---- Copier / coller un nœud, y compris d'un pipeline à l'autre.
  const [canPaste, setCanPaste] = useState(() => copiedNode() !== null)
  const [notice, setNotice] = useState<string | null>(null)
  useEffect(() => {
    if (!notice) return
    const t = window.setTimeout(() => setNotice(null), 4000)
    return () => window.clearTimeout(t)
  }, [notice])
  const copySelected = () => {
    const a = selection?.type === 'agent' ? agents.find((ag) => ag.id === selection.id) : undefined
    if (!a) return
    void guard(async () => {
      await copyNode(a)
      setCanPaste(true)
      setNotice(`« ${a.name} » copié : collez-le ici ou dans un autre pipeline (Ctrl+V).`)
    })
  }
  const pasteCopied = () => {
    const copied = copiedNode()
    if (!copied || !pipelineId) return
    void guard(async () => {
      const created = await pasteNode(copied, agents.map((ag) => ag.name))
      await api.pipelineAgentAdd(pipelineId, created.id)
      await refreshAgents()
      await reload()
      setSelection({ type: 'agent', id: created.id })
      setNotice(`« ${created.name} » collé avec ses réglages.`)
    })
  }
  // Raccourcis du canevas, hors des champs de saisie.
  const shortcuts = useRef({ undo, redo, copySelected, pasteCopied })
  shortcuts.current = { undo, redo, copySelected, pasteCopied }
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return
      const el = e.target as HTMLElement | null
      if (el && (el.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName) || el.closest('[role=dialog]'))) return
      if (window.getSelection()?.toString()) return
      const key = e.key.toLowerCase()
      const action = key === 'z' ? (e.shiftKey ? 'redo' : 'undo') : key === 'y' ? 'redo' : key === 'c' ? 'copySelected' : key === 'v' ? 'pasteCopied' : null
      if (!action) return
      e.preventDefault()
      shortcuts.current[action]()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])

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
      stopReplay()
      resetLive()
      if (stepMode) await api.debugArm(pipelineId)
      await api.pipelineRun(pipelineId, runTitle.trim() || 'Exécution manuelle', composeInput(runInput, params, values))
      setRunOpen(false)
      setLive(true)
    })

  /** Disposition automatique : une colonne par étape (plus long chemin depuis une entrée), les relecteurs sous leur auteur. */
  const autoLayout = () =>
    guard(async () => {
      const flow = edges.filter((e) => !['review', 'loop', 'dialogue'].includes(e.kind))
      const level = new Map<string, number>(inPipeline.map((a) => [a.id, 0]))
      // Relaxation bornée : suffit pour un graphe sans cycle, et ne boucle pas si un cycle s'est glissé.
      for (let pass = 0; pass < inPipeline.length; pass++) {
        for (const e of flow) level.set(e.to_agent_id, Math.max(level.get(e.to_agent_id) ?? 0, (level.get(e.from_agent_id) ?? 0) + 1))
      }
      for (const e of edges.filter((x) => ['review', 'loop', 'dialogue'].includes(x.kind))) {
        if (!flow.some((f) => f.to_agent_id === e.to_agent_id || f.from_agent_id === e.to_agent_id)) level.set(e.to_agent_id, level.get(e.from_agent_id) ?? 0)
      }
      const rows = new Map<number, number>()
      const after: NodeMove[] = []
      for (const a of inPipeline) {
        const col = level.get(a.id) ?? 0
        const row = rows.get(col) ?? 0
        rows.set(col, row + 1)
        after.push({ id: a.id, x: 80 + col * 300, y: 80 + row * 190 })
      }
      await commit({ positions: positionsOf(inPipeline.map((a) => a.id)) }, { positions: after })
      setLayoutVersion((v) => v + 1)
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
        <LibraryDialog pipelines={pipelines} current={pipelineId} />
        <TemplatesDialog primary onCreated={setPipelineId} />
        <div className="order-last ml-auto">
          <PresenceBar />
        </div>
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
              <Button size="sm" variant="outline" title="Ranger les agents en colonnes, dans l’ordre d’exécution" disabled={inPipeline.length === 0} onClick={() => void autoLayout()}>
                <LayoutGrid className="size-3.5" /> Disposer
              </Button>
              {detail && <AdvisorDialog detail={detail} onChanged={async () => void (await Promise.all([reload(), refreshAgents()]))} />}
              <EvalDialog pipeline={pipeline} />
              <ParamsDialog pipeline={pipeline} onSaved={() => undefined} />
              <ModelAllDialog pipeline={pipeline} agents={agents.filter((x) => detail?.agent_ids.includes(x.id))} onDone={() => void Promise.all([refreshAgents(), reload()])} />
              <ModeDialog pipeline={pipeline} agents={agents.filter((x) => detail?.agent_ids.includes(x.id))} />
              <GuardrailsDialog pipeline={pipeline} />
              <SharedMemoryDialog pipeline={pipeline} />
              {adminTeam && <AccessDialog pipeline={pipeline} />}
              <TriggerDialog pipeline={pipeline} onSaved={() => void Promise.all([refreshPipelines(), reload()])} />
              <VersionHistory
                entityType="pipeline"
                entityId={pipeline.id}
                currentText=""
                loadCurrent={loadCurrentSnapshot}
                toText={(c) => snapshotAsText(c, agents)}
                onSnapshot={(label) => api.pipelineSnapshot(pipeline.id, label)}
                onRestored={() => void Promise.all([refreshPipelines(), refreshAgents(), reload()])}
              />
              <Button
                size="sm"
                variant={replaying ? 'default' : 'outline'}
                title="Rejouer une exécution passée sur le canevas : les agents s’animent comme en direct, avec une barre de temps."
                onClick={() => (replaying ? stopReplay() : startReplay())}
              >
                <Rewind className="size-3.5" /> Rejouer
              </Button>
              <Button size="sm" variant="outline" onClick={() => setExportOpen(true)}>
                <Download className="size-3.5" /> Exporter
              </Button>
              <Button size="sm" onClick={() => setRunOpen(true)} disabled={inPipeline.length === 0}>
                <Play className="size-3.5" /> Lancer
              </Button>
              <DeletePipeline
                pipeline={pipeline}
                onDeleted={async () => {
                  await Promise.all([refreshPipelines(), refreshAgents()])
                }}
              />
            </div>
          </>
        )}
      </div>
      {error && <p className="border-b bg-destructive/10 px-3 py-1.5 text-sm text-destructive">{error}</p>}

      {!pipeline ? (
        <div className="flex flex-1 items-center justify-center p-6">
          <div className="grid w-full max-w-2xl gap-4">
            <div>
              <h2 className="text-lg font-semibold">Bienvenue dans AgentForge</h2>
              <p className="text-sm text-muted-foreground">Trois étapes pour avoir une équipe d’agents qui travaille.</p>
            </div>
            <ol className="grid gap-3 text-sm">
              <li className="grid gap-2 rounded-lg border p-3">
                <b>1. Connecter un modèle</b>
                <span className="text-xs text-muted-foreground">Clé API (Gemini, Anthropic, OpenAI), Ollama en local, ou votre abonnement Claude Code.</span>
                <div>
                  <Button size="sm" variant="outline" onClick={() => useAppStore.getState().setView('settings')}>
                    Ouvrir les réglages
                  </Button>
                </div>
              </li>
              <li className="grid gap-2 rounded-lg border p-3">
                <b>2. Créer ou importer une équipe</b>
                <span className="text-xs text-muted-foreground">Partez d’un modèle prêt à l’emploi, d’un paquet AgentForge exporté, ou d’un pipeline vide à dessiner.</span>
                <div className="flex flex-wrap gap-2">
                  <TemplatesDialog onCreated={setPipelineId} />
                  <Button size="sm" variant="outline" onClick={() => setImportOpen(true)}>
                    <FolderInput className="size-3.5" /> Importer
                  </Button>
                  <Button size="sm" variant="outline" onClick={() => setNewPipeline(true)}>
                    <Plus className="size-3.5" /> Pipeline vide
                  </Button>
                </div>
              </li>
              <li className="grid gap-1 rounded-lg border p-3">
                <b>3. Lancer</b>
                <span className="text-xs text-muted-foreground">Choisissez le pipeline, cliquez sur « Lancer », décrivez la tâche. Le mode « Harnais » laisse la plateforme piloter l’équipe jusqu’au bout.</span>
              </li>
            </ol>
          </div>
        </div>
      ) : (
        <div className="grid min-h-0 flex-1" style={{ gridTemplateColumns: `${leftCollapsed ? '2.5rem' : '220px'} minmax(0, 1fr) ${rightCollapsed ? '2.5rem' : '380px'}` }}>
          {leftCollapsed ? (
            <PanelRail side="left" label={`Agents (${inPipeline.length})`} onExpand={() => togglePanel('studioLeft')} />
          ) : (
          <aside className="flex min-h-0 flex-col gap-2 overflow-y-auto border-r p-3">
            <div className="flex items-center justify-between text-xs font-medium tracking-wide text-muted-foreground uppercase">
              Agents ({inPipeline.length})
              <button type="button" title="Réduire ce panneau" aria-label="Réduire le panneau des agents" onClick={() => togglePanel('studioLeft')} className="rounded p-1 hover:bg-accent hover:text-foreground">
                <PanelLeftClose className="size-4" />
              </button>
            </div>
            {inPipeline.map((a) => (
              <div key={a.id} className={`group flex items-center rounded-lg border hover:bg-accent ${selAgent?.id === a.id ? 'bg-accent' : ''}`}>
                <button type="button" onClick={() => setSelection({ type: 'agent', id: a.id })} className="min-w-0 flex-1 p-2 text-left text-sm">
                  <div className="truncate font-medium">{a.name}</div>
                  <div className="truncate text-xs text-muted-foreground">{a.role}</div>
                </button>
                <ConfirmDelete
                  title={`Supprimer l’agent « ${a.name} » ?`}
                  description="L’agent est supprimé de l’application et de tous les pipelines, avec ses liens, sa mémoire et ses réglages. Pour seulement l’enlever de ce pipeline, ouvrez-le et choisissez « Retirer du pipeline »."
                  onConfirm={async () => {
                    await api.agentDelete(a.id)
                    setSelection(null)
                    await refreshAgents()
                    await reload()
                  }}
                  size="icon-xs"
                  triggerTitle="Supprimer cet agent"
                  className="mr-1 opacity-0 group-hover:opacity-100 focus-visible:opacity-100"
                />
              </div>
            ))}
            <Button size="sm" variant="outline" onClick={() => void createAgent()}>
              <Plus className="size-3.5" /> Nouvel agent
            </Button>
            <div className="grid gap-1.5" data-testid="add-node">
              <Label className="text-xs">Ajouter un nœud sans IA</Label>
              <SimpleSelect<NodeKind>
                value={null}
                onChange={(kind) => void createNode(kind)}
                placeholder="Condition, HTTP, script…"
                options={(Object.keys(NODE_KINDS) as NodeKind[]).map((k) => ({ value: k, label: NODE_KINDS[k].label }))}
              />
            </div>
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
          )}

          <div className="relative min-h-0 min-w-0">
            {live && !replaying && (waitingHuman.length > 0 || waitingApprovals.length > 0) && (
              <div className="absolute inset-x-3 top-3 z-30 grid max-h-[60%] gap-2 overflow-auto" data-testid="studio-waiting">
                {waitingApprovals.map((a) => (
                  <ApprovalPanel key={`${a.task_id}:${a.from_agent_id}:${a.to_agent_id}`} approval={a} agents={inPipeline} onDone={loadWaiting} />
                ))}
                {waitingHuman.map((r) => (
                  <HumanPanel key={r.id} collapsible request={r} agents={[...inPipeline, orchestratorAgent(inPipeline[0])]} onDone={loadWaiting} />
                ))}
              </div>
            )}
            {showLive &&
              consoles.map((id, i) => {
                const shown = id === ORCHESTRATOR_ID ? (orchestratorActive || replayHasOrchestrator ? orchestratorAgent(inPipeline[0]) : undefined) : inPipeline.find((a) => a.id === id)
                return shown ? <AgentConsole key={shown.id} agent={shown} index={i} onClose={() => closeConsole(id)} onRaise={() => raiseConsole(id)} /> : null
              })}
            <PipelineCanvas
              key={`${pipelineId}:${layoutVersion}`}
              agents={inPipeline}
              edges={edges}
              selection={selection}
              onSelect={setSelection}
              onConnect={(f, t) => void connect(f, t)}
              onMove={move}
              live={showLive}
              orchestratorActive={orchestratorActive || replayHasOrchestrator}
              deco={deco}
              onDecoChange={changeDeco}
              onMoveMany={moveMany}
              history={{ canUndo: history.current.undo.length > 0, canRedo: history.current.redo.length > 0, undo, redo }}
              clipboard={{ canCopy: selection?.type === 'agent', canPaste, copy: copySelected, paste: pasteCopied }}
              advice={advice}
              onAdvice={openAdvisor}
            />
            {notice && (
              <div className="pointer-events-none absolute bottom-4 left-1/2 z-20 -translate-x-1/2 rounded-md border bg-card px-3 py-1.5 text-xs shadow" role="status" data-testid="canvas-notice">
                {notice}
              </div>
            )}
            {replaying && pipelineId && <ReplayBar key={pipelineId} pipelineId={pipelineId} agents={inPipeline} />}
          </div>

          {rightCollapsed ? (
            <PanelRail side="right" label={selAgent ? `Inspecteur — ${selAgent.name}` : 'Inspecteur'} onExpand={() => togglePanel('studioRight')} />
          ) : (
          <aside className="relative min-h-0 overflow-y-auto border-l">
            <button type="button" title="Réduire ce panneau" aria-label="Réduire l’inspecteur" onClick={() => togglePanel('studioRight')} className="absolute top-3.5 right-2 z-10 rounded p-1 text-muted-foreground hover:bg-accent hover:text-foreground">
              <PanelRightClose className="size-4" />
            </button>
            <Tabs defaultValue="inspect" className="gap-0">
              <TabsList className="m-3 mr-10">
                <TabsTrigger value="inspect">Inspecteur</TabsTrigger>
                <TabsTrigger value="activity">Activité ({liveSteps.length})</TabsTrigger>
                <TabsTrigger value="feed">Échanges ({liveMessages.length})</TabsTrigger>
              </TabsList>
              <TabsContent value="inspect">
                {selAgent ? (
                  <AgentEditor
                    key={selAgent.id}
                    agent={selAgent}
                    pipelineId={pipelineId}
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
          )}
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
            <label className="flex items-start gap-2 rounded-md border p-2 text-sm" title="Débogueur : l’exécution s’arrête avant chaque agent ; vous voyez sa consigne, pouvez la corriger, puis avancer d’un agent ou continuer.">
              <Switch checked={stepMode} onCheckedChange={setStepMode} />
              <span>
                Pas à pas
                <span className="block text-xs text-muted-foreground">
                  Pause avant chaque agent pour voir et corriger sa consigne.
                  {breakpointCount > 0 ? ` ${breakpointCount} point${breakpointCount > 1 ? 's' : ''} d’arrêt posé${breakpointCount > 1 ? 's' : ''} sur ce pipeline : l’exécution s’y arrêtera même sans le pas à pas.` : ' Vous pouvez aussi poser un point d’arrêt sur un agent (pastille en haut à gauche du nœud).'}
                </span>
              </span>
            </label>
            {issues.length > 0 && (
              <ul className="grid gap-1 rounded-md border p-2 text-xs">
                {issues.map((i) => (
                  <li key={i.text} className={i.level === 'error' ? 'text-state-error' : 'text-state-waiting'}>
                    {i.level === 'error' ? '✖ ' : '⚠ '}
                    {i.text}
                  </li>
                ))}
              </ul>
            )}
          </div>
          <DialogFooter>
            <Button disabled={(!runInput.trim() && params.length === 0) || params.some((p) => p.required && !(values[p.key] ?? '').trim())} onClick={() => void run()}>
              <Play className="size-4" /> {issues.some((i) => i.level === 'error') ? 'Exécuter quand même' : 'Exécuter'}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  )
}
