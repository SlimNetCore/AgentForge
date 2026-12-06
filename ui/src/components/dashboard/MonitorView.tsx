import { useCallback, useEffect, useRef, useState } from 'react'

import { SimpleSelect } from '@/components/SimpleSelect'
import { Badge } from '@/components/ui/badge'
import { Input } from '@/components/ui/input'
import { api } from '@/lib/api'
import type { Task } from '@/lib/types'
import { TASK_COLORS, TASK_LABELS, timeAgo } from '@/lib/ui'
import { cn } from '@/lib/utils'
import { useAppStore } from '@/stores/app'
import { useLiveStore } from '@/stores/live'

import { TaskDetail } from './TaskDetail'
import { CompareRuns } from './CompareRuns'
import { ConfirmDelete } from '@/components/ConfirmDelete'
import { Activity, Trash2 } from 'lucide-react'
import { EmptyState } from '@/components/EmptyState'
import { Button } from '@/components/ui/button'

/** Monitoring : liste des exécutions à gauche, suivi détaillé de l'exécution choisie à droite. */
export function MonitorView() {
  const { agents, pipelines } = useAppStore()
  const finished = useLiveStore((s) => s.finishedCount)
  const taskStatus = useLiveStore((s) => s.taskStatus)
  const liveSteps = useLiveStore((s) => s.steps)
  const [tasks, setTasks] = useState<Task[]>([])
  const [selected, setSelected] = useState<string | null>(null)
  const [query, setQuery] = useState('')
  const [statusFilter, setStatusFilter] = useState<'all' | Task['status'] | 'waiting'>('all')
  const [pipelineFilter, setPipelineFilter] = useState('all')
  const approvalTick = useLiveStore((s) => s.approvalTick)
  const [waiting, setWaiting] = useState<Set<string>>(new Set())
  useEffect(() => {
    void Promise.all([api.approvalsPending(), api.humanPending()]).then(([a, h]) => setWaiting(new Set([...a.map((x) => x.task_id), ...h.map((x) => x.task_id)])))
    void reloadRef.current?.()
  }, [approvalTick])

  const reload = useCallback(async () => setTasks(await api.taskList(300)), [])
  const reloadRef = useRef<(() => Promise<void>) | null>(null)
  reloadRef.current = reload
  useEffect(() => {
    void reload()
  }, [reload, finished])
  // Une exécution lancée pendant que la vue est ouverte apparaît dès son premier événement.
  const liveTaskCount = new Set(liveSteps.map((s) => s.task_id)).size
  useEffect(() => {
    void reload()
  }, [reload, liveTaskCount])

  const q = query.trim().toLowerCase()
  const visible = tasks.filter((t) => {
    const st = taskStatus[t.id] ?? t.status
    if (statusFilter === 'waiting' ? !waiting.has(t.id) : statusFilter !== 'all' && st !== statusFilter) return false
    if (pipelineFilter !== 'all' && (t.pipeline_id ?? 'none') !== pipelineFilter) return false
    return !q || t.title.toLowerCase().includes(q) || (t.external_ref ?? '').toLowerCase().includes(q) || (t.error ?? '').toLowerCase().includes(q)
  })
  const task = visible.find((t) => t.id === selected) ?? visible[0]
  const pipelineName = (id: string | null) => pipelines.find((p) => p.id === id)?.name ?? '—'

  return (
    <div className="grid h-full min-h-0 grid-cols-[220px_1fr] lg:grid-cols-[300px_1fr]">
      <aside className="min-h-0 overflow-y-auto border-r p-3">
        <div className="mb-2 text-xs font-medium tracking-wide text-muted-foreground uppercase">
          Exécutions ({visible.length}
          {visible.length !== tasks.length && ` sur ${tasks.length}`})
        </div>
        <div className="mb-2 grid gap-1.5">
          <Input value={query} placeholder="Rechercher (titre, référence, erreur)…" onChange={(e) => setQuery(e.target.value)} />
          <div className="grid grid-cols-2 gap-1.5">
            <SimpleSelect
              value={statusFilter}
              onChange={setStatusFilter}
              options={[
                { value: 'all', label: 'Tous les états' },
                { value: 'running', label: 'En cours' },
                { value: 'waiting', label: 'En attente de vous' },
                { value: 'succeeded', label: 'Réussies' },
                { value: 'failed', label: 'En échec' },
                { value: 'cancelled', label: 'Annulées' },
              ]}
            />
            <SimpleSelect
              value={pipelineFilter}
              onChange={setPipelineFilter}
              options={[{ value: 'all', label: 'Tous les pipelines' }, ...pipelines.map((p) => ({ value: p.id, label: p.name })), { value: 'none', label: 'Essais d’agent' }]}
            />
          </div>
        </div>
        {tasks.length === 0 && (
          <EmptyState
            icon={Activity}
            title="Aucune exécution pour l’instant"
            action={
              <Button size="sm" onClick={() => useAppStore.getState().setView('studio')}>
                Ouvrir le Studio
              </Button>
            }
          >
            Chaque lancement de pipeline apparaît ici, avec ce que chaque agent a reçu, répondu et coûté. Lancez un pipeline depuis le Studio pour voir la première.
          </EmptyState>
        )}
        {tasks.length > 0 && visible.length === 0 && <p className="text-sm text-muted-foreground">Aucune exécution ne correspond aux filtres. Élargissez la recherche ou l’état choisi.</p>}
        <ul className="grid gap-1.5">
          {visible.map((t) => {
            const st = taskStatus[t.id] ?? t.status
            return (
              <li key={t.id}>
                <button
                  type="button"
                  onClick={() => setSelected(t.id)}
                  className={cn('w-full rounded-lg border p-2 text-left text-sm hover:bg-accent/50', task?.id === t.id && 'bg-accent')}
                >
                  <div className="truncate font-medium">{t.title}</div>
                  {waiting.has(t.id) && <div className="mt-0.5 text-[11px] font-medium text-amber-300">✋ Vous êtes attendu</div>}
                  <div className="mt-1 flex items-center justify-between gap-2 text-[11px] text-muted-foreground">
                    <span className="truncate">{pipelineName(t.pipeline_id)} · {timeAgo(t.created_at)}</span>
                    <Badge className={cn('border-0', TASK_COLORS[st])}>{TASK_LABELS[st]}</Badge>
                  </div>
                </button>
              </li>
            )
          })}
        </ul>
      </aside>
      <section className="flex min-h-0 min-w-0 flex-col p-4">
        {task ? (
          <>
            <div className="mb-2 flex items-center gap-3">
              <h2 className="min-w-0 flex-1 truncate text-lg font-semibold">{task.title}</h2>
              <CompareRuns tasks={tasks} initial={task.id} />
              <ConfirmDelete
                title="Supprimer cette exécution ?"
                description="Sa trace (étapes, échanges, sorties) et les fichiers qu’elle a produits sont effacés définitivement."
                onConfirm={async () => {
                  await api.taskDelete(task.id)
                  setSelected(null)
                  await reload()
                }}
                variant="outline"
                size="sm"
                trigger={<Trash2 className="size-3.5" />}
                triggerTitle="Supprimer cette exécution"
                disabled={(taskStatus[task.id] ?? task.status) === 'running'}
              />
            </div>
            <TaskDetail key={task.id} task={task} agents={agents} status={taskStatus[task.id] ?? task.status} />
          </>
        ) : (
          <p className="text-sm text-muted-foreground">Sélectionnez une exécution.</p>
        )}
      </section>
    </div>
  )
}
