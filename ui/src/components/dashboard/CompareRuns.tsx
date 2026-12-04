import { GitCompareArrows } from 'lucide-react'
import { useEffect, useState } from 'react'

import { DiffView } from '@/components/DiffView'
import { SimpleSelect } from '@/components/SimpleSelect'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { api } from '@/lib/api'
import type { AgentStep, Task } from '@/lib/types'
import { TASK_LABELS } from '@/lib/ui'
import { cn } from '@/lib/utils'

import { fmtUsage, sumUsage } from './TaskDetail'

interface Summary {
  task: Task
  steps: AgentStep[]
  output: string
  durationMs: number
}

const outputOf = (t: Task): string => {
  const outputs = (t.output as { outputs?: Record<string, string> } | null)?.outputs
  return outputs ? Object.values(outputs).join(String.fromCharCode(10, 10)) : ''
}
const fmtDuration = (ms: number) => (ms < 60_000 ? `${(ms / 1000).toFixed(1)} s` : `${Math.floor(ms / 60_000)} min ${Math.round((ms % 60_000) / 1000)} s`)

async function summarize(task: Task): Promise<Summary> {
  const steps = await api.taskSteps(task.id)
  const times = steps.map((s) => new Date(s.created_at).getTime())
  return { task, steps, output: outputOf(task), durationMs: times.length > 1 ? Math.max(...times) - Math.min(...times) : 0 }
}

/** Comparaison de deux exécutions : indicateurs côte à côte, puis différences entre leurs sorties finales. */
export function CompareRuns({ tasks, initial }: { tasks: Task[]; initial?: string }) {
  const [open, setOpen] = useState(false)
  const [a, setA] = useState<string | null>(null)
  const [b, setB] = useState<string | null>(null)
  const [left, setLeft] = useState<Summary | null>(null)
  const [right, setRight] = useState<Summary | null>(null)

  // À l'ouverture : l'exécution affichée, et la précédente du même pipeline si elle existe.
  useEffect(() => {
    if (!open) return
    const current = tasks.find((t) => t.id === initial) ?? tasks[0]
    const previous = tasks.find((t) => t.id !== current?.id && t.pipeline_id === current?.pipeline_id) ?? tasks.find((t) => t.id !== current?.id)
    setA(previous?.id ?? null)
    setB(current?.id ?? null)
  }, [open, initial, tasks])

  useEffect(() => {
    const t = tasks.find((x) => x.id === a)
    setLeft(null)
    if (t) void summarize(t).then(setLeft)
  }, [a, tasks])
  useEffect(() => {
    const t = tasks.find((x) => x.id === b)
    setRight(null)
    if (t) void summarize(t).then(setRight)
  }, [b, tasks])

  const options = tasks.map((t) => ({ value: t.id, label: `${t.title} — ${new Date(t.created_at).toLocaleString('fr-FR', { day: '2-digit', month: '2-digit', hour: '2-digit', minute: '2-digit' })}` }))
  const count = (s: Summary, kind: string) => s.steps.filter((x) => x.kind === kind).length
  const rows: { label: string; value: (s: Summary) => string; num?: (s: Summary) => number }[] = [
    { label: 'État', value: (s) => TASK_LABELS[s.task.status] },
    { label: 'Durée', value: (s) => fmtDuration(s.durationMs), num: (s) => s.durationMs },
    { label: 'Passages d’agent', value: (s) => `${count(s, 'input')}`, num: (s) => count(s, 'input') },
    { label: 'Appels d’outil', value: (s) => `${count(s, 'tool_call')}`, num: (s) => count(s, 'tool_call') },
    { label: 'Erreurs', value: (s) => `${s.steps.filter((x) => x.is_error).length}`, num: (s) => s.steps.filter((x) => x.is_error).length },
    { label: 'Consommation', value: (s) => fmtUsage(sumUsage(s.steps)), num: (s) => sumUsage(s.steps).tokensIn + sumUsage(s.steps).tokensOut },
    { label: 'Longueur de la sortie', value: (s) => `${s.output.length.toLocaleString('fr-FR')} caractères`, num: (s) => s.output.length },
  ]

  return (
    <>
      <Button size="sm" variant="outline" disabled={tasks.length < 2} onClick={() => setOpen(true)}>
        <GitCompareArrows className="size-3.5" /> Comparer
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="flex max-h-[92vh] w-[96vw] flex-col gap-3 overflow-y-auto sm:max-w-6xl">
          <DialogHeader>
            <DialogTitle>Comparer deux exécutions</DialogTitle>
            <DialogDescription>Utile après un changement de prompt, de modèle ou de pipeline : ce qui a changé dans le déroulé et dans le résultat.</DialogDescription>
          </DialogHeader>
          <div className="grid gap-3 sm:grid-cols-2">
            <SimpleSelect value={a} onChange={setA} placeholder="Exécution A" options={options} />
            <SimpleSelect value={b} onChange={setB} placeholder="Exécution B" options={options} />
          </div>
          {left && right ? (
            <>
              <table className="w-full text-sm">
                <thead className="text-left text-xs text-muted-foreground">
                  <tr>
                    <th className="pb-1 font-medium" />
                    <th className="pb-1 font-medium">A</th>
                    <th className="pb-1 font-medium">B</th>
                    <th className="pb-1 font-medium">Écart (B − A)</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((r) => {
                    const delta = r.num ? r.num(right) - r.num(left) : null
                    const base = r.num ? r.num(left) : 0
                    return (
                      <tr key={r.label} className="border-t">
                        <td className="py-1.5 pr-3 text-muted-foreground">{r.label}</td>
                        <td className="py-1.5 pr-3">{r.value(left)}</td>
                        <td className="py-1.5 pr-3">{r.value(right)}</td>
                        <td className={cn('py-1.5 tabular-nums', delta === null || delta === 0 ? 'text-muted-foreground' : '')}>
                          {delta === null ? '' : delta === 0 ? 'identique' : `${delta > 0 ? '+' : '−'}${base > 0 ? `${Math.abs(Math.round((delta / base) * 100))} %` : Math.abs(delta)}`}
                        </td>
                      </tr>
                    )
                  })}
                </tbody>
              </table>
              <div>
                <div className="mb-1 text-xs font-medium text-muted-foreground">Différences entre les sorties finales</div>
                {left.output || right.output ? (
                  <DiffView before={left.output} after={right.output} beforeLabel={`A — ${left.task.title}`} afterLabel={`B — ${right.task.title}`} />
                ) : (
                  <p className="text-sm text-muted-foreground">Aucune des deux exécutions n’a de sortie finale.</p>
                )}
              </div>
            </>
          ) : (
            <p className="text-sm text-muted-foreground">{a && b ? 'Chargement…' : 'Choisissez deux exécutions.'}</p>
          )}
        </DialogContent>
      </Dialog>
    </>
  )
}
