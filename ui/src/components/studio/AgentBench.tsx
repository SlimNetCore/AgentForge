import { FlaskConical, Play, Square } from 'lucide-react'
import { useEffect, useState } from 'react'

import { DiffView } from '@/components/DiffView'
import { RichText } from '@/components/RichText'
import { SimpleSelect } from '@/components/SimpleSelect'
import { fmtUsage, sumUsage } from '@/components/dashboard/TaskDetail'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import { Textarea } from '@/components/ui/textarea'
import { api, errorMessage } from '@/lib/api'
import type { Agent, AgentStep, LlmProvider, Task } from '@/lib/types'
import { TASK_COLORS, TASK_LABELS } from '@/lib/ui'
import { cn } from '@/lib/utils'
import { useLiveStore } from '@/stores/live'

import { ModelPicker } from './ModelPicker'

const PROVIDERS = [
  { value: 'ollama' as const, label: 'Ollama (local)' },
  { value: 'openai' as const, label: 'OpenAI' },
  { value: 'anthropic' as const, label: 'Anthropic' },
]

const STEP_LABEL: Record<string, string> = {
  input: 'Lecture de la consigne…',
  plan: 'Plan rédigé',
  decision: 'Décision prise',
  reflection: 'Réflexion',
  tool_call: 'Appel d’outil',
  observation: 'Résultat d’outil',
  final: 'Réponse rédigée',
}

interface Result {
  task: Task | null
  steps: AgentStep[]
  output: string
}

/** Suit un essai jusqu'à sa fin, puis charge sa sortie et sa consommation. */
function useRun(taskId: string | null): Result & { status: Task['status'] | null; activity: string } {
  const live = useLiveStore((s) => (taskId ? s.taskStatus[taskId] : undefined))
  const lastStep = useLiveStore((s) => (taskId ? [...s.steps].reverse().find((x) => x.task_id === taskId && x.kind !== 'usage') : undefined))
  const [res, setRes] = useState<Result>({ task: null, steps: [], output: '' })

  useEffect(() => {
    setRes({ task: null, steps: [], output: '' })
    if (!taskId) return
    let cancelled = false
    const load = async () => {
      const [tasks, steps] = await Promise.all([api.taskList(100), api.taskSteps(taskId)])
      if (cancelled) return
      const task = tasks.find((t) => t.id === taskId) ?? null
      const outputs = (task?.output as { outputs?: Record<string, string> } | null)?.outputs
      setRes({ task, steps, output: outputs ? (Object.values(outputs)[0] ?? '') : '' })
    }
    void load()
    return () => {
      cancelled = true
    }
  }, [taskId, live])

  const status = taskId ? (live ?? res.task?.status ?? 'running') : null
  return { ...res, status, activity: lastStep ? (STEP_LABEL[lastStep.kind] ?? lastStep.kind) : 'Démarrage…' }
}

function RunCard({ title, taskId, run }: { title: string; taskId: string; run: ReturnType<typeof useRun> }) {
  const active = run.status === 'running' || run.status === 'pending'
  const usage = sumUsage(run.steps)
  const times = run.steps.map((s) => new Date(s.created_at).getTime())
  const duration = times.length > 1 ? (Math.max(...times) - Math.min(...times)) / 1000 : 0
  return (
    <div className="flex min-w-0 flex-col gap-2 rounded-lg border p-3">
      <div className="flex flex-wrap items-center gap-2 text-sm">
        <span className="font-medium">{title}</span>
        {run.status && <Badge className={cn('border-0', TASK_COLORS[run.status])}>{TASK_LABELS[run.status]}</Badge>}
        {active && <span className="text-xs text-amber-300">{run.activity}</span>}
        {active && (
          <Button size="xs" variant="destructive" className="ml-auto" onClick={() => void api.taskCancel(taskId)}>
            <Square className="size-3" /> Arrêter
          </Button>
        )}
      </div>
      {!active && (
        <div className="text-xs text-muted-foreground">
          {duration.toFixed(1)} s{(usage.tokensIn > 0 || usage.tokensOut > 0) && <> · {fmtUsage(usage)}</>}
        </div>
      )}
      {run.task?.error && <pre className="rounded bg-red-500/10 p-2 text-xs whitespace-pre-wrap text-red-200">{run.task.error}</pre>}
      {!active && <RichText text={run.output} empty="Aucune sortie." />}
    </div>
  )
}

/** Banc d'essai : exécute l'agent seul sur une consigne, et compare au besoin une variante (prompt ou modèle). */
export function AgentBench({ agent }: { agent: Agent }) {
  const [open, setOpen] = useState(false)
  const [input, setInput] = useState('')
  const [variant, setVariant] = useState(false)
  const [bPrompt, setBPrompt] = useState(agent.system_prompt)
  const [bProvider, setBProvider] = useState<LlmProvider>(agent.provider)
  const [bModel, setBModel] = useState(agent.model)
  const [ids, setIds] = useState<{ a: string | null; b: string | null }>({ a: null, b: null })
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

  // À l'ouverture, la variante part de la configuration actuelle (brouillon compris).
  useEffect(() => {
    if (open) {
      setBPrompt(agent.system_prompt)
      setBProvider(agent.provider)
      setBModel(agent.model)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open])

  const a = useRun(ids.a)
  const b = useRun(ids.b)
  const done = (r: typeof a) => r.status === 'succeeded'

  const start = async () => {
    setBusy(true)
    setError(null)
    try {
      const ta = await api.agentTest(agent, input, variant ? 'A' : null)
      const tb = variant ? await api.agentTest({ ...agent, system_prompt: bPrompt, provider: bProvider, model: bModel }, input, 'B') : null
      setIds({ a: ta.id, b: tb?.id ?? null })
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setBusy(false)
    }
  }

  return (
    <>
      <Button type="button" variant="outline" onClick={() => setOpen(true)}>
        <FlaskConical className="size-4" /> Tester
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="flex max-h-[92vh] w-[96vw] flex-col gap-3 overflow-y-auto sm:max-w-6xl">
          <DialogHeader>
            <DialogTitle>Banc d’essai — {agent.name}</DialogTitle>
            <DialogDescription>
              L’agent est exécuté seul avec sa configuration affichée dans l’éditeur, même non enregistrée. Chaque essai consomme des jetons et apparaît dans « Suivi des agents ».
            </DialogDescription>
          </DialogHeader>

          <div className="grid gap-1.5">
            <Label htmlFor="bench-input">Consigne d’essai</Label>
            <Textarea id="bench-input" rows={3} value={input} onChange={(e) => setInput(e.target.value)} placeholder="Ex. : Écris une histoire de 10 lignes sur un lapin curieux." />
          </div>

          <label className="flex items-center gap-2 text-sm">
            <Switch checked={variant} onCheckedChange={setVariant} />
            Comparer avec une variante (B)
          </label>
          {variant && (
            <div className="grid gap-3 rounded-lg border p-3 sm:grid-cols-2">
              <div className="grid gap-1.5">
                <Label>Prompt système de la variante B</Label>
                <Textarea rows={6} value={bPrompt} onChange={(e) => setBPrompt(e.target.value)} />
              </div>
              <div className="grid content-start gap-3">
                <div className="grid gap-1.5">
                  <Label>Fournisseur (B)</Label>
                  <SimpleSelect<LlmProvider> value={bProvider} onChange={setBProvider} options={PROVIDERS} />
                </div>
                <div className="grid gap-1.5">
                  <Label>Modèle (B)</Label>
                  <ModelPicker provider={bProvider} value={bModel} onChange={setBModel} />
                </div>
              </div>
            </div>
          )}

          <div className="flex items-center gap-2">
            <Button disabled={busy || !input.trim()} onClick={() => void start()}>
              <Play className="size-4" /> {variant ? 'Lancer A et B' : 'Lancer l’essai'}
            </Button>
            {error && <span className="text-sm text-destructive">{error}</span>}
          </div>

          {ids.a && (
            <div className={cn('grid gap-3', ids.b && 'lg:grid-cols-2')}>
              <RunCard title={ids.b ? 'A — configuration actuelle' : 'Résultat'} taskId={ids.a} run={a} />
              {ids.b && <RunCard title="B — variante" taskId={ids.b} run={b} />}
            </div>
          )}
          {ids.b && done(a) && done(b) && (
            <div>
              <div className="mb-1 text-xs font-medium text-muted-foreground">Différences entre A et B</div>
              <DiffView before={a.output} after={b.output} beforeLabel="A — configuration actuelle" afterLabel="B — variante" />
            </div>
          )}
        </DialogContent>
      </Dialog>
    </>
  )
}
