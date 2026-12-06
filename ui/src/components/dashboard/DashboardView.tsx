import { PipelineUsageCard } from './PipelineUsageCard'
import { Activity, Brain, CheckCircle2, Workflow } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'

import { MessageList } from '@/components/canvas/ConversationInspector'
import { TaskDetail } from './TaskDetail'
import { ActivityCharts } from './ActivityCharts'
import { CostInsights } from './CostInsights'
import { EmptyState } from '@/components/EmptyState'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Dialog, DialogContent, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { api, errorMessage } from '@/lib/api'
import { Markdown } from '@/components/chat/Markdown'
import type { AgentStat, AgentStep, DashboardStats, Skill, Task } from '@/lib/types'
import { timeAgo } from '@/lib/ui'
import { TaskBadge } from '@/components/StatusBadge'
import { useAppStore } from '@/stores/app'
import { useLiveStore } from '@/stores/live'

function Stat({ icon, label, value, hint }: { icon: React.ReactNode; label: string; value: string; hint?: string }) {
  return (
    <Card size="sm">
      <CardHeader>
        <CardTitle className="flex items-center gap-2 text-sm font-medium text-muted-foreground">
          {icon} {label}
        </CardTitle>
      </CardHeader>
      <CardContent>
        <div className="text-3xl font-semibold">{value}</div>
        {hint && <div className="text-xs text-muted-foreground">{hint}</div>}
      </CardContent>
    </Card>
  )
}

export function DashboardView() {
  const { agents, pipelines } = useAppStore()
  const finished = useLiveStore((s) => s.finishedCount)
  const liveMessages = useLiveStore((s) => s.messages)
  const taskStatus = useLiveStore((s) => s.taskStatus)

  const [stats, setStats] = useState<DashboardStats | null>(null)
  const [tasks, setTasks] = useState<Task[]>([])
  const [pending, setPending] = useState<Skill[]>([])
  const [error, setError] = useState<string | null>(null)
  const [detail, setDetail] = useState<Task | null>(null)

  const reload = useCallback(async () => {
    try {
      const [s, t, sk] = await Promise.all([api.dashboardStats(), api.taskList(30), api.skillList()])
      setStats(s)
      setTasks(t)
      setPending(sk.filter((x) => x.status === 'pending'))
      setError(null)
    } catch (e) {
      setError(errorMessage(e))
    }
  }, [])

  useEffect(() => {
    void reload()
  }, [reload, finished])
  useEffect(() => {
    const t = setInterval(() => void reload(), 10_000)
    return () => clearInterval(t)
  }, [reload])

  const liveStepCount = useLiveStore((s) => s.steps.length)
  const [decisions, setDecisions] = useState<AgentStep[]>([])
  const [agentStats, setAgentStats] = useState<AgentStat[]>([])
  useEffect(() => {
    void api.agentStats().then(setAgentStats)
  }, [finished])
  useEffect(() => {
    void api.decisionsRecent(30).then(setDecisions)
  }, [finished, liveStepCount])

  const pipelineName = (id: string | null) => pipelines.find((p) => p.id === id)?.name ?? '—'
  const statusOf = (t: Task) => taskStatus[t.id] ?? t.status
  const pct = stats?.success_rate == null ? '—' : `${Math.round(stats.success_rate * 100)} %`

  const decide = async (s: Skill, status: 'approved' | 'rejected') => {
    await api.skillSetStatus(s.id, status)
    await reload()
  }

  return (
    <div className="h-full overflow-y-auto p-5">
      <div className="flex flex-col gap-5">
        {error && <p className="text-sm text-destructive">{error}</p>}
        <div className="grid grid-cols-2 gap-4 lg:grid-cols-4">
          <Stat icon={<Workflow className="size-4" />} label="Pipelines actifs" value={`${stats?.pipelines_enabled ?? 0}`} hint={`${stats?.pipelines_total ?? 0} au total · ${agents.length} agents`} />
          <Stat icon={<Activity className="size-4" />} label="Tâches en cours" value={`${stats?.tasks_active ?? 0}`} hint={`${stats?.tasks_total ?? 0} au total`} />
          <Stat icon={<CheckCircle2 className="size-4" />} label="Taux de succès" value={pct} hint={`${stats?.tasks_succeeded ?? 0} réussies · ${stats?.tasks_failed ?? 0} en échec`} />
          <Stat icon={<Brain className="size-4" />} label="Skills appris" value={`${stats?.skills_learned ?? 0}`} hint={`${stats?.skills_pending ?? 0} à valider`} />
        </div>

        {pending.length > 0 && (
          <Card size="sm" className="border-state-waiting/40">
            <CardHeader>
              <CardTitle>Skills appris en attente de validation</CardTitle>
            </CardHeader>
            <CardContent className="flex flex-col gap-2">
              {pending.map((s) => (
                <div key={s.id} className="flex items-center justify-between gap-3 rounded-lg border p-2 text-sm">
                  <div className="min-w-0">
                    <div className="truncate font-medium">{s.name}</div>
                    <div className="truncate text-xs text-muted-foreground">{s.description}</div>
                  </div>
                  <div className="flex shrink-0 gap-2">
                    <Button size="sm" onClick={() => void decide(s, 'approved')}>Approuver</Button>
                    <Button size="sm" variant="outline" onClick={() => void decide(s, 'rejected')}>Rejeter</Button>
                  </div>
                </div>
              ))}
            </CardContent>
          </Card>
        )}

        <div className="grid grid-cols-1 gap-4 [&>*]:min-w-0">
          <Card size="sm">
            <CardHeader>
              <CardTitle>Tâches récentes</CardTitle>
            </CardHeader>
            <CardContent>
              {tasks.length === 0 ? (
                <EmptyState
                  icon={Workflow}
                  title="Aucune tâche pour l’instant"
                  action={
                    <Button size="sm" onClick={() => useAppStore.getState().setView('studio')}>
                      Ouvrir le Studio
                    </Button>
                  }
                >
                  Les dernières exécutions s’affichent ici avec leur état et leur durée. Lancez un pipeline depuis le Studio pour remplir ce tableau.
                </EmptyState>
              ) : (
                <div className="overflow-x-auto">
                  <table className="w-full text-sm">
                    <thead className="text-left text-xs text-muted-foreground">
                      <tr>
                        <th className="py-1 pr-3 font-medium">Tâche</th>
                        <th className="py-1 pr-3 font-medium">Pipeline</th>
                        <th className="py-1 pr-3 font-medium">Statut</th>
                        <th className="py-1 font-medium">Début</th>
                      </tr>
                    </thead>
                    <tbody>
                      {tasks.map((t) => {
                        const st = statusOf(t)
                        return (
                          <tr key={t.id} className="cursor-pointer border-t hover:bg-accent/50" onClick={() => setDetail(t)}>
                            <td className="max-w-xl truncate py-1.5 pr-3">
                              {t.external_ref && <span className="mr-1 text-muted-foreground">{t.external_ref}</span>}
                              {t.title}
                            </td>
                            <td className="py-1.5 pr-3 text-muted-foreground">{pipelineName(t.pipeline_id)}</td>
                            <td className="py-1.5 pr-3">
                              <TaskBadge status={st} />
                            </td>
                            <td className="py-1.5 text-muted-foreground">{timeAgo(t.created_at)}</td>
                          </tr>
                        )
                      })}
                    </tbody>
                  </table>
                </div>
              )}
            </CardContent>
          </Card>

          <div>
            <CostInsights agents={agents} pipelines={pipelines} />
            <ActivityCharts agents={agents} agentStats={agentStats} />
          </div>

          <Card size="sm">
            <CardHeader>
              <CardTitle>Statistiques par agent</CardTitle>
            </CardHeader>
            <CardContent className="overflow-x-auto">
              {agentStats.length === 0 ? (
                <EmptyState icon={Activity} title="Pas encore de statistiques">
                  Après la première exécution, vous verrez ici pour chaque agent ses passages, son taux de réussite, ses jetons et son coût.
                </EmptyState>
              ) : (
                <table className="w-full text-sm">
                  <thead className="text-left text-xs text-muted-foreground">
                    <tr>
                      {['Agent', 'Passages', 'Durée moy.', 'Outils', 'Décisions', 'Erreurs', 'Rejets en revue', 'Jetons (entrée / sortie)', 'Coût'].map((h) => (
                        <th key={h} className="pb-1.5 pr-3 font-medium whitespace-nowrap">
                          {h}
                        </th>
                      ))}
                    </tr>
                  </thead>
                  <tbody>
                    {agentStats.map((s) => (
                      <tr key={s.agent_id} className="border-t">
                        <td className="py-1.5 pr-3 font-medium">{agents.find((a) => a.id === s.agent_id)?.name ?? <span className="text-muted-foreground">(agent supprimé)</span>}</td>
                        <td className="py-1.5 pr-3">{s.runs}</td>
                        <td className="py-1.5 pr-3">{s.avg_seconds >= 60 ? `${(s.avg_seconds / 60).toFixed(1)} min` : `${s.avg_seconds.toFixed(1)} s`}</td>
                        <td className="py-1.5 pr-3">{s.tool_calls}</td>
                        <td className="py-1.5 pr-3">{s.decisions}</td>
                        <td className={`py-1.5 pr-3 ${s.errors > 0 ? 'text-state-error' : ''}`}>{s.errors}</td>
                        <td className={`py-1.5 pr-3 ${s.rejections > 0 ? 'text-state-waiting' : ''}`}>{s.rejections}</td>
                        <td className="py-1.5 pr-3 whitespace-nowrap">
                          {s.input_tokens.toLocaleString('fr-FR')} / {s.output_tokens.toLocaleString('fr-FR')}
                        </td>
                        <td className="py-1.5">{s.cost_usd == null ? '—' : `${s.cost_usd.toFixed(2)} $`}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}
            </CardContent>
          </Card>

          <PipelineUsageCard pipelines={pipelines} />

          <Card size="sm" className="max-h-[28rem]">
            <CardHeader>
              <CardTitle>Décisions autonomes des agents</CardTitle>
            </CardHeader>
            <CardContent className="min-h-0 flex-1 overflow-y-auto">
              {decisions.length === 0 ? (
                <EmptyState icon={Brain} title="Aucune décision consignée">
                  Quand un agent tranche seul un point important (choix technique, hypothèse, contournement), il le note ici pour que vous puissiez le relire.
                </EmptyState>
              ) : (
                <ul className="grid gap-2">
                  {decisions.map((d) => (
                    <li key={d.id} className="rounded-md border border-fuchsia-500/30 bg-fuchsia-500/5 p-2 text-sm">
                      <div className="mb-1 flex items-center justify-between gap-2 text-xs text-muted-foreground">
                        <span className="font-medium text-foreground">{agents.find((a) => a.id === d.agent_id)?.name ?? 'Agent'}</span>
                        <span>
                          {tasks.find((t) => t.id === d.task_id)?.title ?? 'Tâche'} · {timeAgo(d.created_at)}
                        </span>
                      </div>
                      <Markdown text={d.content} plain />
                    </li>
                  ))}
                </ul>
              )}
            </CardContent>
          </Card>

          <Card size="sm" className="max-h-[28rem]">
            <CardHeader>
              <CardTitle>Activité en direct</CardTitle>
            </CardHeader>
            <CardContent className="min-h-0 flex-1 overflow-y-auto px-0">
              <MessageList messages={[...liveMessages].reverse().slice(0, 30)} agents={agents} empty="Aucune activité récente." />
            </CardContent>
          </Card>
        </div>
      </div>

      <Dialog open={!!detail} onOpenChange={(o) => !o && setDetail(null)}>
        <DialogContent className="flex h-[92vh] w-[96vw] max-w-none flex-col overflow-hidden sm:max-w-[min(1400px,96vw)]">
          <DialogHeader>
            <DialogTitle>{detail?.title}</DialogTitle>
          </DialogHeader>
          {detail && <TaskDetail key={detail.id} task={detail} agents={agents} status={statusOf(detail)} />}
        </DialogContent>
      </Dialog>
    </div>
  )
}
