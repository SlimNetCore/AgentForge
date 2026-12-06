import { Pause, Play, SkipBack, SkipForward, X } from 'lucide-react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'

import { Button } from '@/components/ui/button'
import { api, errorMessage } from '@/lib/api'
import { buildTimeline, describeEvent, fmtClock, stateAt, type Timeline } from '@/lib/replay'
import type { Agent, Task } from '@/lib/types'
import { TASK_LABELS } from '@/lib/ui'
import { cn } from '@/lib/utils'
import { pairKey, useLiveStore, type PairActivity } from '@/stores/live'
import { useReplayStore } from '@/stores/replay'

const SPEEDS = [0.5, 1, 2, 5, 20]
const EMPTY: Timeline = { events: [], duration: 0, realDuration: 0 }

/**
 * Rejeu d'une exécution passée sur le canevas : les nœuds s'allument, les liens s'animent et l'activité défile
 * comme en direct, avec une barre de temps pour avancer, reculer ou sauter d'un événement à l'autre.
 */
export function ReplayBar({ pipelineId, agents }: { pipelineId: string; agents: Agent[] }) {
  const taskId = useReplayStore((s) => s.taskId)
  const setTask = useReplayStore((s) => s.setTask)
  const stop = useReplayStore((s) => s.stop)
  const [tasks, setTasks] = useState<Task[] | null>(null)
  const [timeline, setTimeline] = useState<Timeline>(EMPTY)
  const [t, setT] = useState(0)
  const [playing, setPlaying] = useState(false)
  const [speed, setSpeed] = useState(1)
  const [error, setError] = useState<string | null>(null)

  // Exécutions terminées de ce pipeline, la plus récente d'abord.
  useEffect(() => {
    let cancelled = false
    void api
      .taskList(200)
      .then((all) => {
        if (cancelled) return
        const mine = all.filter((x) => x.pipeline_id === pipelineId && x.status !== 'running' && x.status !== 'pending')
        setTasks(mine)
        if (mine.length && !mine.some((x) => x.id === useReplayStore.getState().taskId)) setTask(mine[0].id)
      })
      .catch((e) => setError(errorMessage(e)))
    return () => {
      cancelled = true
    }
  }, [pipelineId, setTask])

  useEffect(() => {
    if (!taskId) return
    let cancelled = false
    setPlaying(false)
    void Promise.all([api.taskSteps(taskId), api.taskMessages(taskId)])
      .then(([steps, messages]) => {
        if (cancelled) return
        seen.current = { played: -1, pairs: {} }
        setTimeline(buildTimeline(steps, messages))
        setT(0)
        setPlaying(true)
      })
      .catch((e) => setError(errorMessage(e)))
    return () => {
      cancelled = true
    }
  }, [taskId])

  // L'horloge du rejeu.
  const speedRef = useRef(speed)
  speedRef.current = speed
  useEffect(() => {
    if (!playing) return
    let prev = performance.now()
    const id = setInterval(() => {
      const now = performance.now()
      const dt = (now - prev) * speedRef.current
      prev = now
      setT((x) => Math.min(x + dt, timeline.duration))
    }, 80)
    return () => clearInterval(id)
  }, [playing, timeline])
  useEffect(() => {
    if (playing && timeline.duration > 0 && t >= timeline.duration) setPlaying(false)
  }, [playing, t, timeline])

  // L'état rejoué alimente le même store que le direct : le canevas, les consoles et l'activité le montrent tels quels.
  const state = useMemo(() => stateAt(timeline, t), [timeline, t])
  const seen = useRef<{ played: number; pairs: Record<string, PairActivity> }>({ played: -1, pairs: {} })
  useEffect(() => {
    if (!taskId || state.played === seen.current.played) return
    const now = Date.now()
    // Un lien reste animé quelques secondes après un échange : on ne ranime que les échanges qui viennent d'être joués.
    const pairs: Record<string, PairActivity> = {}
    const fresh = state.played > seen.current.played && seen.current.played >= 0 ? timeline.events.slice(seen.current.played, state.played) : []
    for (const m of state.messages) {
      const key = pairKey(m.from_agent_id, m.to_agent_id)
      pairs[key] = { summary: m.summary, kind: m.kind, at: fresh.some((e) => e.message?.id === m.id) ? now : (seen.current.pairs[key]?.at ?? 0) }
    }
    seen.current = { played: state.played, pairs }
    useLiveStore.setState({
      steps: state.steps,
      messages: state.messages,
      nodeStatus: state.nodeStatus,
      nodeStartedAt: state.nodeStartedAt,
      nodeEndedAt: state.nodeEndedAt,
      nodeTask: Object.fromEntries(Object.keys(state.nodeStatus).map((id) => [id, taskId])),
      pairs,
      streams: {},
    })
  }, [state, taskId, timeline])
  // En quittant, le canevas retrouve son état normal.
  useEffect(() => () => useLiveStore.getState().reset(), [])

  const agentName = useCallback((id: string) => (id === 'platform-orchestrator' ? 'L’orchestrateur' : (agents.find((a) => a.id === id)?.name ?? 'Un agent')), [agents])
  const current = state.played > 0 ? timeline.events[state.played - 1] : undefined
  const jump = (dir: 1 | -1) => {
    setPlaying(false)
    const i = dir === 1 ? state.played : state.played - 2
    const target = timeline.events[Math.max(0, Math.min(i, timeline.events.length - 1))]
    if (target) setT(dir === -1 && state.played <= 1 ? 0 : target.at)
  }
  const toggle = () => {
    if (!playing && t >= timeline.duration) setT(0)
    setPlaying((p) => !p)
  }
  const pct = (at: number) => (timeline.duration > 0 ? (at / timeline.duration) * 100 : 0)
  // Repères de la frise : limités pour rester lisibles sur les longues exécutions.
  const marks = useMemo(() => {
    const step = Math.max(1, Math.ceil(timeline.events.length / 240))
    return timeline.events.filter((e, i) => i % step === 0 || e.message || e.step?.is_error)
  }, [timeline])

  return (
    <div
      className="absolute inset-x-3 bottom-3 z-30 rounded-lg border bg-card/95 p-2.5 shadow-lg backdrop-blur"
      data-testid="replay-bar"
      role="region"
      aria-label="Rejeu d’une exécution"
      onKeyDown={(e) => {
        if (e.target instanceof HTMLSelectElement) return
        if (e.key === ' ') {
          e.preventDefault()
          toggle()
        } else if (e.key === 'ArrowRight') jump(1)
        else if (e.key === 'ArrowLeft') jump(-1)
      }}
    >
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-xs font-medium">Rejeu</span>
        <select
          className="h-7 max-w-64 rounded-md border bg-background px-1.5 text-xs"
          aria-label="Exécution à rejouer"
          value={taskId ?? ''}
          onChange={(e) => setTask(e.target.value)}
        >
          {(tasks ?? []).map((x) => (
            <option key={x.id} value={x.id}>
              {x.title || 'Sans titre'} — {TASK_LABELS[x.status]} — {new Date(x.created_at).toLocaleString('fr-FR', { dateStyle: 'short', timeStyle: 'short' })}
            </option>
          ))}
        </select>
        <Button size="sm" variant="outline" className="h-7 px-2" title="Événement précédent (←)" aria-label="Événement précédent" disabled={state.played === 0} onClick={() => jump(-1)}>
          <SkipBack className="size-3.5" />
        </Button>
        <Button size="sm" className="h-7 px-2" title={playing ? 'Pause (espace)' : 'Lecture (espace)'} aria-label={playing ? 'Pause' : 'Lecture'} disabled={timeline.events.length === 0} onClick={toggle}>
          {playing ? <Pause className="size-3.5" /> : <Play className="size-3.5" />}
        </Button>
        <Button size="sm" variant="outline" className="h-7 px-2" title="Événement suivant (→)" aria-label="Événement suivant" disabled={state.played >= timeline.events.length} onClick={() => jump(1)}>
          <SkipForward className="size-3.5" />
        </Button>
        <div className="flex items-center rounded-md border" role="group" aria-label="Vitesse">
          {SPEEDS.map((s) => (
            <button key={s} type="button" aria-pressed={speed === s} className={cn('h-7 px-1.5 text-[11px] tabular-nums first:rounded-l-md last:rounded-r-md', speed === s ? 'bg-primary text-primary-foreground' : 'text-muted-foreground hover:bg-accent')} onClick={() => setSpeed(s)}>
              {s}×
            </button>
          ))}
        </div>
        <span className="text-xs text-muted-foreground tabular-nums" data-testid="replay-progress">
          {state.played}/{timeline.events.length} · {fmtClock(current?.real ?? 0)} / {fmtClock(timeline.realDuration)}
        </span>
        <Button size="sm" variant="ghost" className="ml-auto h-7 px-2" title="Quitter le rejeu" aria-label="Quitter le rejeu" onClick={stop}>
          <X className="size-3.5" /> Quitter
        </Button>
      </div>

      <div className="relative mt-2 h-5">
        <div className="absolute inset-x-0 top-2 h-1 rounded bg-muted" />
        <div className="absolute top-2 left-0 h-1 rounded bg-primary" style={{ width: `${pct(Math.min(t, timeline.duration))}%` }} />
        {marks.map((e, i) => (
          <span
            key={i}
            className={cn('absolute top-1 h-3 w-px', e.step?.is_error ? 'bg-state-error' : e.message ? 'bg-sky-400' : e.step?.kind === 'final' ? 'bg-state-success' : 'bg-muted-foreground/40')}
            style={{ left: `${pct(e.at)}%` }}
          />
        ))}
        <div className="absolute top-0.5 size-4 -translate-x-1/2 rounded-full border-2 border-primary bg-background" style={{ left: `${pct(Math.min(t, timeline.duration))}%` }} />
        <input
          type="range"
          className="absolute inset-0 w-full cursor-pointer opacity-0"
          aria-label="Position dans l’exécution"
          min={0}
          max={Math.max(1, Math.round(timeline.duration))}
          value={Math.round(t)}
          onChange={(e) => {
            setPlaying(false)
            setT(Number(e.target.value))
          }}
        />
      </div>

      <p className="mt-1 truncate text-xs text-muted-foreground" data-testid="replay-event">
        {error
          ? error
          : tasks && tasks.length === 0
            ? 'Aucune exécution terminée à rejouer pour ce pipeline : lancez-le d’abord.'
            : timeline.events.length === 0
              ? 'Cette exécution n’a laissé aucune trace à rejouer.'
              : current
                ? describeEvent(current, agentName)
                : 'Début de l’exécution.'}
        {timeline.events.length > 0 && <span className="ml-2 opacity-60">Les attentes de plus de 2,5 s sont raccourcies.</span>}
      </p>
    </div>
  )
}
