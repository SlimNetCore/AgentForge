import { fmtClockMs } from '@/lib/time'
import { Activity, AlertTriangle, CheckCircle2, Eye, FileText, FolderSearch, Globe, Maximize2, Minimize2, PenLine, Play, Square, SquareTerminal, Wrench, X } from 'lucide-react'
import { useEffect, useMemo, useRef, useState } from 'react'

import { Button } from '@/components/ui/button'
import { api, errorMessage } from '@/lib/api'
import type { Agent, AgentStat, AgentStep, Task } from '@/lib/types'
import { cn } from '@/lib/utils'
import { useAppStore } from '@/stores/app'
import { useLiveStore } from '@/stores/live'

const fmtClock = fmtClockMs
const fmtSpan = (ms: number) => {
  const s = Math.max(0, Math.round(ms / 1000))
  return s < 60 ? `${s} s` : `${Math.floor(s / 60)} min ${String(s % 60).padStart(2, '0')} s`
}
/** Arguments vides ou marqués comme coupés : la réponse du modèle a dépassé sa longueur maximale. */
const cutCall = (s: AgentStep) => s.kind === 'tool_call' && (s.content.trim() === '{}' || s.content.includes('_arguments_tronques')) && /write|png|pdf|create|edit/i.test(s.name ?? '')
const firstLine = (text: string, max = 140) => (text.split('\n').find((l) => l.trim()) ?? '').trim().slice(0, max)

type FileMode = 'write' | 'read' | 'explore' | 'web'
interface TouchedFile {
  path: string
  mode: FileMode
  tool: string
  at: string
  /** L'appel n'a pas encore rendu son résultat. */
  pending: boolean
  failed: boolean
}

const FILE_MODES: Record<FileMode, { label: string; icon: typeof Eye; color: string }> = {
  write: { label: 'modifié', icon: PenLine, color: 'text-amber-300' },
  read: { label: 'lu', icon: Eye, color: 'text-sky-300' },
  explore: { label: 'exploré', icon: FolderSearch, color: 'text-muted-foreground' },
  web: { label: 'page web', icon: Globe, color: 'text-violet-300' },
}
const PATH_KEYS = ['path', 'file_path', 'filepath', 'filename', 'file', 'target', 'directory', 'dir', 'url', 'uri']

/** Fichier (ou adresse) visé par un appel d'outil, lu dans ses arguments ; `null` si l'outil n'en vise aucun. */
function targetOf(step: AgentStep): { path: string; mode: FileMode } | null {
  let args: Record<string, unknown>
  try {
    args = JSON.parse(step.content) as Record<string, unknown>
  } catch {
    return null
  }
  if (!args || typeof args !== 'object') return null
  const key = PATH_KEYS.find((k) => typeof args[k] === 'string' && (args[k] as string).trim())
  if (!key) return null
  const tool = (step.name ?? '').toLowerCase()
  const mode: FileMode = key === 'url' || key === 'uri' || /web|fetch|navigate|browser/.test(tool) ? 'web' : /write|edit|create|patch|delete|move|rename|commit|pdf|png|image/.test(tool) ? 'write' : /list|search|glob|grep|find|tree/.test(tool) ? 'explore' : 'read'
  return { path: (args[key] as string).trim() || '(racine)', mode }
}

const STEP_LINE: Record<string, { tag: string; color: string }> = {
  input: { tag: 'entrée', color: 'text-blue-300' },
  plan: { tag: 'plan', color: 'text-sky-300' },
  reflection: { tag: 'réflexion', color: 'text-violet-300' },
  compaction: { tag: 'compaction', color: 'text-state-success' },
  decision: { tag: 'décision', color: 'text-fuchsia-300' },
  tool_call: { tag: 'outil', color: 'text-amber-300' },
  observation: { tag: 'résultat', color: 'text-slate-300' },
  delegation: { tag: 'délègue', color: 'text-indigo-300' },
  question: { tag: 'question', color: 'text-sky-300' },
  answer: { tag: 'réponse', color: 'text-sky-200' },
  retry: { tag: 'nouvel essai', color: 'text-orange-300' },
  fallback: { tag: 'repli de modèle', color: 'text-orange-300' },
  schema: { tag: 'format à corriger', color: 'text-orange-300' },
  guard: { tag: 'garde-fou', color: 'text-sky-300' },
  memory: { tag: 'mémoire', color: 'text-teal-300' },
  shared_memory: { tag: 'mémoire partagée', color: 'text-teal-300' },
  final: { tag: 'terminé', color: 'text-state-success' },
}

/**
 * Console d'un agent pendant une exécution : ce qu'il fait, sa tâche, une estimation de fin, les fichiers
 * qu'il lit ou modifie et son journal en direct. Flotte sur le canevas ; s'agrandit à la demande.
 */
export function AgentConsole({ agent, onClose, index = 0, onRaise }: { agent: Agent; onClose: () => void; index?: number; onRaise?: () => void }) {
  const setView = useAppStore((s) => s.setView)
  const status = useLiveStore((s) => s.nodeStatus[agent.id])
  const liveSteps = useLiveStore((s) => s.steps)
  const startedAt = useLiveStore((s) => s.nodeStartedAt[agent.id])
  const endedAt = useLiveStore((s) => s.nodeEndedAt[agent.id])
  const finished = useLiveStore((s) => s.finishedCount)
  // L'exécution suivie : celle qui a démarré l'agent, sinon celle de sa dernière étape reçue.
  const taskId = useLiveStore((s) => s.nodeTask[agent.id]) ?? [...liveSteps].reverse().find((s) => s.agent_id === agent.id)?.task_id
  const liveTaskStatus = useLiveStore((s) => (taskId ? s.taskStatus[taskId] : undefined))
  const stream = useLiveStore((s) => (taskId ? s.streams[`${taskId}|${agent.id}`] : undefined))
  const streamAt = useLiveStore((s) => (taskId ? s.streamAt[`${taskId}|${agent.id}`] : undefined))

  const [large, setLarge] = useState(false)
  // Position choisie par glisser-déposer sur l'en-tête (null : coin par défaut) ; la taille se règle à la poignée.
  const [pos, setPos] = useState<{ x: number; y: number } | null>(null)
  const box = useRef<HTMLElement>(null)
  const startDrag = (e: React.PointerEvent<HTMLElement>) => {
    if (large || (e.target as HTMLElement).closest('button')) return
    const el = box.current
    const parent = el?.offsetParent as HTMLElement | null
    if (!el || !parent) return
    const [dx, dy] = [e.clientX - el.offsetLeft, e.clientY - el.offsetTop]
    const move = (ev: PointerEvent) =>
      setPos({
        x: Math.min(Math.max(0, ev.clientX - dx), Math.max(0, parent.clientWidth - 80)),
        y: Math.min(Math.max(0, ev.clientY - dy), Math.max(0, parent.clientHeight - 40)),
      })
    const up = () => {
      window.removeEventListener('pointermove', move)
      window.removeEventListener('pointerup', up)
    }
    window.addEventListener('pointermove', move)
    window.addEventListener('pointerup', up)
    e.preventDefault()
  }
  const [stored, setStored] = useState<AgentStep[]>([])
  const [task, setTask] = useState<Task | null>(null)
  const [stat, setStat] = useState<AgentStat | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [now, setNow] = useState(() => Date.now())

  // Étapes déjà enregistrées (console ouverte en cours de route), tâche et durée habituelle de l'agent.
  useEffect(() => {
    let cancelled = false
    setError(null)
    void api.agentStats().then((all) => !cancelled && setStat(all.find((x) => x.agent_id === agent.id) ?? null))
    if (!taskId) return
    void api.taskSteps(taskId).then((all) => !cancelled && setStored(all.filter((s) => s.agent_id === agent.id)))
    void api.taskList(100).then((all) => !cancelled && setTask(all.find((t) => t.id === taskId) ?? null))
    return () => {
      cancelled = true
    }
  }, [agent.id, taskId, finished])

  const running = status === 'running'
  useEffect(() => {
    if (!running) return
    const t = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(t)
  }, [running])

  // Passage en cours : tout ce qui suit la dernière entrée reçue par l'agent.
  const { turn, usage } = useMemo(() => {
    const byId = new Map<string, AgentStep>()
    for (const s of [...stored, ...liveSteps]) if (s.agent_id === agent.id && s.task_id === taskId) byId.set(s.id, s)
    const all = [...byId.values()].sort((a, b) => a.created_at.localeCompare(b.created_at) || a.seq - b.seq)
    let from = 0
    all.forEach((s, i) => {
      if (s.kind === 'input') from = i
    })
    const current = all.slice(from)
    let tokensIn = 0
    let tokensOut = 0
    for (const s of current.filter((x) => x.kind === 'usage')) {
      try {
        const u = JSON.parse(s.content) as { input_tokens?: number; output_tokens?: number }
        tokensIn += u.input_tokens ?? 0
        tokensOut += u.output_tokens ?? 0
      } catch {
        // étape illisible : ignorée
      }
    }
    return { turn: current.filter((s) => s.kind !== 'usage'), usage: { tokensIn, tokensOut } }
  }, [stored, liveSteps, agent.id, taskId])

  const files = useMemo(() => {
    const out = new Map<string, TouchedFile>()
    turn.forEach((s, i) => {
      if (s.kind !== 'tool_call') return
      const target = targetOf(s)
      if (!target) return
      const result = turn.slice(i + 1).find((x) => x.kind === 'observation' && x.name === s.name)
      const previous = out.get(target.path)
      // Un fichier lu puis modifié reste affiché comme modifié.
      const mode = previous?.mode === 'write' ? 'write' : target.mode
      out.delete(target.path)
      out.set(target.path, { path: target.path, mode, tool: s.name ?? '', at: s.created_at, pending: !result && running, failed: !!result?.is_error })
    })
    return [...out.values()].reverse()
  }, [turn, running])

  const last = turn[turn.length - 1]
  const writing = !!stream && now - (streamAt ?? 0) < 2500
  const doing = !last
    ? 'En attente de sa première étape…'
    : writing
      ? 'Rédige sa réponse…'
      : last.kind === 'tool_call'
        ? `Exécute l’outil ${last.name ?? ''}${targetOf(last) ? ` sur ${targetOf(last)?.path}` : ''}…`
        : last.kind === 'observation'
          ? `A reçu le résultat de ${last.name ?? 'l’outil'} ; le modèle décide de la suite…`
          : last.kind === 'input'
            ? 'A reçu sa tâche ; le modèle prépare son plan…'
            : last.kind === 'final'
              ? last.content.trim() ? 'A rendu sa réponse finale.' : 'Le modèle n’a rien répondu (réponse vide ou refusée).'
              : last.kind === 'question'
                ? 'Vous a posé une question : il attend votre réponse.'
                : `${STEP_LINE[last.kind]?.tag ?? last.kind} : ${firstLine(last.content, 90)}`

  const begin = startedAt ?? (turn[0] ? new Date(turn[0].created_at).getTime() : null)
  const elapsed = begin ? (running ? now : (endedAt ?? (last ? new Date(last.created_at).getTime() : now))) - begin : null
  const usual = stat && stat.runs > 0 && stat.avg_seconds > 0 ? stat.avg_seconds * 1000 : null
  const toolCalls = turn.filter((s) => s.kind === 'tool_call').length
  const errors = turn.filter((s) => s.is_error)
  const input = turn.find((s) => s.kind === 'input')?.content ?? ''
  const taskStatus = liveTaskStatus ?? task?.status
  const taskActive = taskStatus === 'running' || taskStatus === 'pending'
  // Une exécution arrêtée à la main n'est pas une erreur de l'agent : le libellé le dit.
  const stopped = taskStatus === 'cancelled' && status !== 'error'
  const stuck = status === 'error' || (!taskActive && !!taskStatus && taskStatus !== 'succeeded' && !turn.some((s) => s.kind === 'final' && s.content.trim()))

  const journal = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (journal.current) journal.current.scrollTop = journal.current.scrollHeight
  }, [turn.length, stream, large])

  const act = async (f: () => Promise<unknown>) => {
    setBusy(true)
    setError(null)
    try {
      await f()
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setBusy(false)
    }
  }

  const tone = running ? 'border-state-running/70' : stopped ? 'border-border' : stuck ? 'border-state-error/70' : status === 'done' ? 'border-state-success/60' : 'border-border'
  return (
    <section
      ref={box}
      className={cn('absolute z-20 flex flex-col overflow-hidden rounded-xl border-2 bg-card shadow-2xl', tone, large ? 'inset-3' : cn('min-h-48 min-w-80 resize', !pos && 'h-[22rem] w-[30rem] max-w-[calc(100%-4.25rem)]', pos && 'h-[22rem] w-[30rem] max-h-full max-w-full'))}
      style={large ? undefined : pos ? { left: pos.x, top: pos.y } : { left: `calc(3.5rem + ${index * 2}rem)`, bottom: `calc(0.75rem + ${index * 2}rem)` }}
      onPointerDownCapture={onRaise}
      data-testid="agent-console"
    >
      <header className={cn('flex items-center gap-2 border-b bg-muted/40 px-3 py-1.5', !large && 'cursor-move select-none touch-none')} title={large ? undefined : 'Glissez l’en-tête pour déplacer la console ; tirez le coin pour la redimensionner'} onPointerDown={startDrag} onDoubleClick={() => setPos(null)}>
        <SquareTerminal className="size-4 shrink-0 text-muted-foreground" />
        <span className="min-w-0 truncate text-sm font-medium">{agent.name}</span>
        <span className={cn('shrink-0 rounded px-1.5 py-0.5 text-[10px] font-medium', running ? 'bg-state-running/15 text-state-running' : stopped ? 'bg-muted text-foreground' : stuck ? 'bg-state-error/15 text-state-error' : status === 'done' ? 'bg-state-success/15 text-state-success' : 'bg-muted text-muted-foreground')}>
          {running ? 'au travail' : stopped ? 'arrêté par vous' : stuck ? 'en erreur' : status === 'done' ? 'terminé' : 'inactif'}
        </span>
        <div className="ml-auto flex items-center gap-1">
          {taskId && taskActive && (
            <Button size="xs" variant="destructive" disabled={busy} title="Arrête toute l’exécution : les agents en cours s’interrompent, ce qui est déjà fait est gardé" onClick={() => void act(() => api.taskCancel(taskId))}>
              <Square className="size-3" /> Arrêter
            </Button>
          )}
          {taskId && stuck && !taskActive && (
            <Button size="xs" disabled={busy} title="Reprend cet agent là où il s’est arrêté (étapes déjà faites conservées), puis ceux qui dépendent de sa sortie" onClick={() => void act(() => api.taskResume(taskId, agent.id))}>
              <Play className="size-3" /> Reprendre
            </Button>
          )}
          <button type="button" className="rounded p-1 text-muted-foreground hover:bg-accent hover:text-foreground" title={large ? 'Réduire la console' : 'Agrandir la console'} aria-label={large ? 'Réduire la console' : 'Agrandir la console'} onClick={() => setLarge(!large)}>
            {large ? <Minimize2 className="size-3.5" /> : <Maximize2 className="size-3.5" />}
          </button>
          <button type="button" className="rounded p-1 text-muted-foreground hover:bg-accent hover:text-foreground" title="Fermer la console" aria-label="Fermer la console" onClick={onClose}>
            <X className="size-3.5" />
          </button>
        </div>
      </header>

      {error && <p className="border-b bg-state-error/10 px-3 py-1 text-xs text-state-error">{error}</p>}
      {stuck && taskActive && <p className="border-b bg-state-error/10 px-3 py-1 text-xs text-state-error">Cet agent a échoué, mais l’exécution continue pour les autres. « Reprendre » sera proposé dès qu’elle sera terminée ou arrêtée.</p>}

      {!taskId ? (
        <p className="p-3 text-sm text-muted-foreground">Cet agent n’a pas encore travaillé depuis l’ouverture de l’application. Lancez le pipeline : sa console se remplira en direct.</p>
      ) : (
        <div className={cn('grid min-h-0 flex-1', large ? 'grid-cols-[minmax(0,22rem)_1fr]' : 'grid-rows-[auto_1fr]')}>
          <div className={cn('grid content-start gap-2 overflow-y-auto p-3 text-xs', large ? 'border-r' : 'max-h-44 border-b')}>
            <div className="flex items-start gap-1.5">
              <Activity className={cn('mt-0.5 size-3.5 shrink-0', running && 'animate-pulse text-state-running')} />
              <span className="min-w-0 font-medium" data-testid="console-doing">{doing}</span>
            </div>

            <div className="grid gap-1 rounded-md border p-2">
              <div className="flex flex-wrap gap-x-3 gap-y-0.5 text-muted-foreground">
                {elapsed !== null && <span>{running ? 'Depuis' : 'Durée'} : <b className="text-foreground">{fmtSpan(elapsed)}</b></span>}
                <span>{turn.length} étape{turn.length > 1 ? 's' : ''} · {toolCalls} outil{toolCalls > 1 ? 's' : ''} (limite : {agent.max_iterations} étapes)</span>
                {(usage.tokensIn > 0 || usage.tokensOut > 0) && <span>{usage.tokensIn.toLocaleString('fr-FR')} jetons lus · {usage.tokensOut.toLocaleString('fr-FR')} écrits</span>}
              </div>
              {running && elapsed !== null && (
                <div data-testid="console-eta">
                  {usual ? (
                    <>
                      <div className="h-1 overflow-hidden rounded bg-muted">
                        <div className={cn('h-full', elapsed > usual ? 'bg-state-waiting' : 'bg-state-running')} style={{ width: `${Math.min(100, (elapsed / usual) * 100)}%` }} />
                      </div>
                      <div className="mt-1 text-muted-foreground">
                        {elapsed <= usual ? <>Fin estimée dans environ <b className="text-foreground">{fmtSpan(usual - elapsed)}</b></> : <>Dépasse sa durée habituelle de <b className="text-orange-300">{fmtSpan(elapsed - usual)}</b></>}
                        {' '}· moyenne de {fmtSpan(usual)} sur {stat?.runs} passage{(stat?.runs ?? 0) > 1 ? 's' : ''}
                      </div>
                    </>
                  ) : (
                    <span className="text-muted-foreground">Pas d’estimation de fin : cet agent n’a pas encore d’historique de durée.</span>
                  )}
                </div>
              )}
            </div>

            {errors.length > 0 && (
              <details className="rounded-md border border-state-error/40 bg-state-error/5 p-2 text-state-error" data-testid="console-errors">
                <summary className="grid cursor-pointer gap-0.5">
                  <span className="flex items-center gap-1 font-medium"><AlertTriangle className="size-3.5" /> {errors.length} erreur{errors.length > 1 ? 's' : ''} dans ce passage <span className="font-normal text-state-error/70">(cliquer pour le détail)</span></span>
                  <span className="break-words opacity-90">Dernière{errors[errors.length - 1].name ? ` (${errors[errors.length - 1].name})` : ''} : {firstLine(errors[errors.length - 1].content, 220)}</span>
                </summary>
                <ul className="mt-2 grid max-h-60 gap-1.5 overflow-y-auto">
                  {[...errors].reverse().map((e) => (
                    <li key={e.id} className="rounded bg-black/30 p-1.5">
                      <div className="mb-0.5 flex items-center gap-1.5 text-[10px] text-state-error/80">
                        <span className="font-mono">{fmtClock(e.created_at)}</span>
                        {e.name && <code>{e.name}</code>}
                      </div>
                      <pre className="font-sans whitespace-pre-wrap break-words">{e.content.slice(0, 1500)}</pre>
                    </li>
                  ))}
                </ul>
              </details>
            )}

            <details open={large}>
              <summary className="cursor-pointer font-medium text-muted-foreground">Tâche{task ? ` — ${task.title}` : ''}</summary>
              <pre className={cn('mt-1 overflow-auto rounded bg-black/30 p-2 font-sans whitespace-pre-wrap', large ? 'max-h-60' : 'max-h-28')}>{input || 'Entrée pas encore reçue.'}</pre>
            </details>

            <details open>
              <summary className="cursor-pointer font-medium text-muted-foreground">Fichiers ({files.length})</summary>
              {files.length === 0 ? (
                <p className="mt-1 text-muted-foreground">Aucun fichier lu ni modifié dans ce passage.</p>
              ) : (
                <ul className="mt-1 grid gap-0.5" data-testid="console-files">
                  {files.map((f) => {
                    const m = FILE_MODES[f.mode]
                    return (
                      <li key={f.path} className={cn('flex items-center gap-1.5 rounded px-1 py-0.5', f.pending && 'bg-state-running/10')} title={`${f.tool} · ${fmtClock(f.at)}`}>
                        <m.icon className={cn('size-3 shrink-0', f.failed ? 'text-state-error' : m.color, f.pending && 'animate-pulse')} />
                        <code className="min-w-0 flex-1 truncate">{f.path}</code>
                        <span className={cn('shrink-0 text-[10px]', f.failed ? 'text-state-error' : m.color)}>{f.failed ? 'échec' : f.pending ? `${m.label === 'modifié' ? 'modification' : m.label === 'lu' ? 'lecture' : m.label} en cours…` : m.label}</span>
                      </li>
                    )
                  })}
                </ul>
              )}
            </details>

            <button type="button" className="justify-self-start text-[11px] text-muted-foreground underline-offset-2 hover:text-foreground hover:underline" onClick={() => setView('monitor')}>
              Ouvrir l’exécution complète dans « Suivi des agents »
            </button>
          </div>

          <div ref={journal} className="min-h-0 overflow-y-auto bg-black/40 p-2 font-mono text-[11px] leading-5" data-testid="console-journal">
            {turn.length === 0 && <div className="text-muted-foreground">Journal vide pour l’instant.</div>}
            {turn.map((s) => {
              const meta = STEP_LINE[s.kind] ?? { tag: s.kind, color: 'text-muted-foreground' }
              const Icon = s.is_error ? AlertTriangle : s.kind === 'tool_call' ? Wrench : s.kind === 'final' ? CheckCircle2 : FileText
              return (
                <div key={s.id} className={cn('flex gap-1.5', s.is_error && 'text-state-error')} title={s.content.slice(0, 1500)}>
                  <span className="shrink-0 text-muted-foreground">{fmtClock(s.created_at)}</span>
                  <Icon className={cn('mt-1 size-3 shrink-0', s.is_error ? 'text-state-error' : meta.color)} />
                  <span className={cn('shrink-0', s.is_error ? 'text-state-error' : meta.color)}>{s.is_error ? 'erreur' : meta.tag}</span>
                  <span className={cn('min-w-0 flex-1', large ? 'break-words whitespace-pre-wrap' : 'truncate')}>
                    {s.name && <b className="font-semibold">{s.name} </b>}
                    {cutCall(s) ? 'appel coupé : contenu trop long pour une seule réponse du modèle' : large ? s.content.slice(0, 1200) : s.kind === 'tool_call' ? (targetOf(s)?.path ?? firstLine(s.content.replace(/\s+/g, ' '))) : firstLine(s.content)}
                  </span>
                </div>
              )
            })}
            {stream && (
              <div className={cn('mt-1 border-l-2 pl-2 whitespace-pre-wrap', writing ? 'border-state-running text-state-running' : 'border-border text-muted-foreground')}>
                {large ? stream : stream.slice(-600)}
                {writing && <span className="animate-pulse">▍</span>}
              </div>
            )}
          </div>
        </div>
      )}
    </section>
  )
}
