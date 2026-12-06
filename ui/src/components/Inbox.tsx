import { Fragment, useEffect, useState, type ReactNode } from 'react'
import { Brain, Bug, Check, ChevronDown, ChevronRight, ExternalLink, Inbox as InboxIcon, MessageCircleQuestion, ShieldAlert, UserCheck, X } from 'lucide-react'

import { HumanPanel } from '@/components/dashboard/HumanPanel'
import { ApprovalPanel } from '@/components/dashboard/RunControls'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { api, errorMessage } from '@/lib/api'
import type { Agent, HumanRequest, PendingApproval, Pipeline, Skill, Task } from '@/lib/types'
import { timeAgo } from '@/lib/ui'
import { cn } from '@/lib/utils'
import { useAppStore } from '@/stores/app'
import { inboxCount, useInbox } from '@/stores/inbox'
import { useLiveStore } from '@/stores/live'

/** Entrée du menu : ouvre la boîte des validations, avec le nombre de demandes en attente. */
export function InboxButton({ wide }: { wide: string }) {
  const count = useInbox(inboxCount)
  const refresh = useInbox((s) => s.refresh)
  const setOpen = useInbox((s) => s.setOpen)
  const approvalTick = useLiveStore((s) => s.approvalTick)
  const finished = useLiveStore((s) => s.finishedCount)

  useEffect(() => {
    void refresh().catch(() => undefined)
  }, [refresh, approvalTick, finished])
  // Filet de sécurité : un skill appris ou une demande dont l'événement aurait été manqué.
  useEffect(() => {
    const id = window.setInterval(() => void refresh().catch(() => undefined), 30000)
    return () => window.clearInterval(id)
  }, [refresh])

  const label = count === 0 ? 'Validations : rien en attente' : `Validations : ${count} en attente de votre réponse`
  return (
    <button
      type="button"
      title={label}
      aria-label={label}
      data-testid="inbox-button"
      onClick={() => setOpen(true)}
      className={cn('relative flex items-center gap-2 rounded-lg px-2.5 py-2 text-left text-sm transition-colors hover:bg-accent', count > 0 && 'font-medium text-state-waiting')}
    >
      <InboxIcon className="size-4 shrink-0" />
      <span className={cn('flex-1 truncate', wide)}>Validations</span>
      {count > 0 && (
        <span data-testid="inbox-count" className="absolute top-0.5 left-6 min-w-4 rounded-full bg-state-waiting px-1 text-center text-[10px] leading-4 font-semibold text-background">
          {count}
        </span>
      )}
    </button>
  )
}

type Send = (run: () => Promise<unknown>) => void

function Row({
  icon,
  title,
  meta,
  since,
  taskId,
  quick,
  detail,
  testid,
}: {
  icon: ReactNode
  title: string
  meta: string
  since: string
  taskId?: string
  quick: (busy: boolean, send: Send) => ReactNode
  detail?: ReactNode
  testid: string
}) {
  const [expanded, setExpanded] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const refresh = useInbox((s) => s.refresh)
  const setOpen = useInbox((s) => s.setOpen)
  const openTask = useAppStore((s) => s.openTask)

  const send: Send = (run) => {
    setBusy(true)
    setError(null)
    run()
      .then(() => refresh())
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setBusy(false))
  }

  return (
    <li className="rounded-lg border border-state-waiting/40 p-3" data-testid={testid}>
      <div className="flex items-start gap-2">
        <span className="mt-0.5 text-state-waiting">{icon}</span>
        <div className="min-w-0 flex-1">
          <div className="text-sm font-medium break-words">{title}</div>
          <div className="text-xs text-muted-foreground">
            {meta} · {timeAgo(since)}
          </div>
        </div>
        {taskId && (
          <Button
            size="sm"
            variant="ghost"
            title="Ouvrir l’exécution dans le suivi"
            aria-label="Ouvrir l’exécution dans le suivi"
            onClick={() => {
              setOpen(false)
              openTask(taskId)
            }}
          >
            <ExternalLink className="size-3.5" />
          </Button>
        )}
      </div>
      <div className="mt-2 flex flex-wrap items-center gap-2">
        {quick(busy, send)}
        {detail && (
          <button type="button" className="ml-auto flex items-center gap-1 text-xs text-muted-foreground hover:text-foreground" aria-expanded={expanded} onClick={() => setExpanded((v) => !v)}>
            {expanded ? <ChevronDown className="size-3.5" /> : <ChevronRight className="size-3.5" />} {expanded ? 'Masquer le détail' : 'Détail et autres réponses'}
          </button>
        )}
      </div>
      {error && <p className="mt-2 text-xs text-destructive">{error}</p>}
      {expanded && detail && <div className="mt-2">{detail}</div>}
    </li>
  )
}

function QuestionReply({ request, busy, send }: { request: HumanRequest; busy: boolean; send: Send }) {
  const [text, setText] = useState('')
  const submit = () => text.trim() && send(() => api.humanAnswer(request.id, text.trim()))
  return (
    <>
      <Input
        className="min-w-40 flex-1"
        value={text}
        placeholder="Votre réponse…"
        aria-label="Votre réponse"
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === 'Enter') submit()
        }}
      />
      <Button size="sm" disabled={busy || !text.trim()} onClick={submit}>
        Répondre
      </Button>
    </>
  )
}

function where(task: Task | undefined, pipelines: Pipeline[]): string {
  if (!task) return 'Exécution'
  const pipeline = pipelines.find((p) => p.id === task.pipeline_id)?.name
  return pipeline ? `${task.title} · ${pipeline}` : task.title
}

function HumanRow({ request, agents, pipelines, task }: { request: HumanRequest; agents: Agent[]; pipelines: Pipeline[]; task?: Task }) {
  const refresh = useInbox((s) => s.refresh)
  const name = agents.find((a) => a.id === request.agent_id)?.name ?? 'Un agent'
  const meta = `${name} · ${where(task, pipelines)}`
  const detail = <HumanPanel request={request} agents={agents} onDone={() => void refresh()} />
  const answer = (a: string) => () => api.humanAnswer(request.id, a)

  if (request.kind === 'breakpoint') {
    return (
      <Row
        testid="inbox-item"
        icon={<Bug className="size-4" />}
        title={request.title}
        meta={meta}
        since={request.requested_at}
        taskId={request.task_id}
        detail={detail}
        quick={(busy, send) => (
          <>
            <Button size="sm" disabled={busy} title="Lancer cet agent puis s’arrêter avant le suivant" onClick={() => send(answer(JSON.stringify({ action: 'step' })))}>
              Pas suivant
            </Button>
            <Button size="sm" variant="secondary" disabled={busy} title="Poursuivre jusqu’au prochain point d’arrêt" onClick={() => send(answer(JSON.stringify({ action: 'continue' })))}>
              Continuer
            </Button>
          </>
        )}
      />
    )
  }
  if (request.kind === 'confirmation') {
    return (
      <Row
        testid="inbox-item"
        icon={<ShieldAlert className="size-4" />}
        title={`Accord demandé : ${request.title}`}
        meta={meta}
        since={request.requested_at}
        taskId={request.task_id}
        detail={detail}
        quick={(busy, send) => (
          <>
            <Button size="sm" disabled={busy} onClick={() => send(answer('approve'))}>
              <Check className="size-3.5" /> Autoriser
            </Button>
            <Button size="sm" variant="destructive" disabled={busy} title="Refuser sans donner de raison (le détail permet d’en donner une)" onClick={() => send(answer('deny: '))}>
              <X className="size-3.5" /> Refuser
            </Button>
          </>
        )}
      />
    )
  }
  return (
    <Row
      testid="inbox-item"
      icon={<MessageCircleQuestion className="size-4" />}
      title={request.title}
      meta={meta}
      since={request.requested_at}
      taskId={request.task_id}
      detail={detail}
      quick={(busy, send) => <QuestionReply request={request} busy={busy} send={send} />}
    />
  )
}

function ApprovalRow({ approval, agents, pipelines, task }: { approval: PendingApproval; agents: Agent[]; pipelines: Pipeline[]; task?: Task }) {
  const refresh = useInbox((s) => s.refresh)
  const name = (id: string) => agents.find((a) => a.id === id)?.name ?? 'un agent'
  return (
    <Row
      testid="inbox-item"
      icon={<UserCheck className="size-4" />}
      title={`Valider la sortie de ${name(approval.from_agent_id)} avant ${name(approval.to_agent_id)}`}
      meta={where(task, pipelines)}
      since={approval.requested_at}
      taskId={approval.task_id}
      detail={<ApprovalPanel approval={approval} agents={agents} onDone={() => void refresh()} />}
      quick={(busy, send) => (
        <>
          <Button size="sm" disabled={busy} title="Transmettre la sortie telle quelle" onClick={() => send(() => api.approvalDecide(approval.task_id, approval.from_agent_id, true, null, null))}>
            <Check className="size-3.5" /> Approuver
          </Button>
          <span className="min-w-0 flex-1 truncate text-xs text-muted-foreground">{approval.content.replace(/\s+/g, ' ').slice(0, 140)}</span>
        </>
      )}
    />
  )
}

function SkillRow({ skill, agents }: { skill: Skill; agents: Agent[] }) {
  const owner = agents.find((a) => a.id === skill.agent_id)?.name
  return (
    <Row
      testid="inbox-item"
      icon={<Brain className="size-4" />}
      title={`Skill appris : ${skill.name}`}
      meta={owner ? `${owner} · ${skill.description}` : skill.description}
      since={skill.created_at}
      detail={<pre className="max-h-56 overflow-auto rounded bg-muted p-2 text-xs whitespace-pre-wrap">{skill.content}</pre>}
      quick={(busy, send) => (
        <>
          <Button size="sm" disabled={busy} onClick={() => send(() => api.skillSetStatus(skill.id, 'approved'))}>
            <Check className="size-3.5" /> Approuver
          </Button>
          <Button size="sm" variant="outline" disabled={busy} onClick={() => send(() => api.skillSetStatus(skill.id, 'rejected'))}>
            <X className="size-3.5" /> Rejeter
          </Button>
        </>
      )}
    />
  )
}

/** Boîte unique : toutes les demandes qui attendent une personne, avec une réponse en un clic. */
export function InboxDialog() {
  const { approvals, humans, skills, tasks, open, setOpen, refresh } = useInbox()
  const agents = useAppStore((s) => s.agents)
  const pipelines = useAppStore((s) => s.pipelines)
  const count = approvals.length + humans.length + skills.length

  useEffect(() => {
    if (open) void refresh().catch(() => undefined)
  }, [open, refresh])

  // Les plus anciennes d'abord : ce sont celles qui bloquent depuis le plus longtemps.
  const runs = [
    ...humans.map((h) => ({ at: h.requested_at, key: `h-${h.id}`, node: <HumanRow request={h} agents={agents} pipelines={pipelines} task={tasks[h.task_id]} /> })),
    ...approvals.map((a) => ({ at: a.requested_at, key: `a-${a.task_id}-${a.from_agent_id}`, node: <ApprovalRow approval={a} agents={agents} pipelines={pipelines} task={tasks[a.task_id]} /> })),
  ].sort((x, y) => x.at.localeCompare(y.at))

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogContent className="flex max-h-[85vh] flex-col sm:max-w-2xl" data-testid="inbox">
        <DialogHeader>
          <DialogTitle>Validations en attente{count > 0 ? ` (${count})` : ''}</DialogTitle>
          <DialogDescription>Tout ce qui attend votre réponse, toutes exécutions confondues. Les plus anciennes demandes sont en tête.</DialogDescription>
        </DialogHeader>
        <div className="-mr-2 flex min-h-0 flex-col gap-4 overflow-y-auto pr-2">
          {count === 0 && (
            <div className="flex flex-col items-center gap-2 py-10 text-center text-sm text-muted-foreground" data-testid="inbox-empty">
              <Check className="size-6 text-state-success" />
              Rien n’attend votre réponse.
              <span className="text-xs">Les questions des agents, les demandes d’accord, les validations d’étape et les skills appris arrivent ici.</span>
            </div>
          )}
          {runs.length > 0 && (
            <section>
              <h3 className="mb-2 text-xs font-medium text-muted-foreground">Exécutions bloquées ({runs.length})</h3>
              <ul className="flex flex-col gap-2">
                {runs.map((r) => (
                  <Fragment key={r.key}>{r.node}</Fragment>
                ))}
              </ul>
            </section>
          )}
          {skills.length > 0 && (
            <section>
              <h3 className="mb-2 text-xs font-medium text-muted-foreground">Skills appris à valider ({skills.length})</h3>
              <ul className="flex flex-col gap-2">
                {skills.map((s) => (
                  <SkillRow key={s.id} skill={s} agents={agents} />
                ))}
              </ul>
            </section>
          )}
        </div>
      </DialogContent>
    </Dialog>
  )
}
