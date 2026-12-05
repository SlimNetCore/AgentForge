import { Bot, Hammer, Send, Square, Trash2, User, Workflow } from 'lucide-react'
import { useEffect, useMemo, useRef, useState } from 'react'

import { Markdown } from '@/components/chat/Markdown'
import { SimpleSelect } from '@/components/SimpleSelect'
import { ModelPicker } from '@/components/studio/ModelPicker'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import { Textarea } from '@/components/ui/textarea'
import { api, errorMessage } from '@/lib/api'
import { PROVIDERS } from '@/lib/providers'
import type { LlmProvider } from '@/lib/types'
import { useAppStore } from '@/stores/app'
import { useLiveStore } from '@/stores/live'

interface Turn {
  role: 'user' | 'assistant'
  content: string
  /** Pipelines construits ou modifiés pendant ce tour (ouverts dans le Studio). */
  pipelines?: string[]
  error?: boolean
}

const KEY = 'agentforge.assistant'
const BUILD_TOOLS: Record<string, string> = {
  create_agent: 'Création d’un agent',
  create_skill: 'Création d’un skill',
  create_pipeline: 'Création du pipeline',
  add_agent_to_pipeline: 'Ajout d’un agent au pipeline',
  link_agents: 'Liaison des agents',
  set_pipeline_mode: 'Réglage du mode',
  describe_pipeline: 'Vérification du pipeline',
  open_in_studio: 'Mise en page dans le Studio',
  platform_overview: 'Lecture de l’existant',
}

interface Saved {
  provider: LlmProvider
  model: string
  turns: Turn[]
  autoOpen: boolean
}

const load = (): Saved => {
  try {
    return { provider: 'gemini', model: '', turns: [], autoOpen: true, ...(JSON.parse(localStorage.getItem(KEY) ?? '{}') as Partial<Saved>) }
  } catch {
    return { provider: 'gemini', model: '', turns: [], autoOpen: true }
  }
}

/** Chat avec l'Assistant : questions comme avec un harnais, et construction de pipelines déléguée à l'agent. */
export function AssistantView() {
  const [saved, setSaved] = useState<Saved>(load)
  const { provider, model, turns, autoOpen } = saved
  const [text, setText] = useState('')
  const [taskId, setTaskId] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const { refreshAgents, refreshPipelines, setPipelineId, setView } = useAppStore()
  const status = useLiveStore((s) => (taskId ? s.taskStatus[taskId] : undefined))
  const steps = useLiveStore((s) => s.steps)
  const bottom = useRef<HTMLDivElement>(null)
  const busy = taskId !== null

  const patch = (p: Partial<Saved>) =>
    setSaved((s) => {
      const next = { ...s, ...p }
      localStorage.setItem(KEY, JSON.stringify(next))
      return next
    })

  // Actions de l'agent pendant l'exécution en cours.
  const activity = useMemo(
    () =>
      steps
        .filter((s) => s.task_id === taskId && s.kind === 'tool_call' && s.name)
        .map((s) => ({ id: s.id, name: s.name ?? '', label: BUILD_TOOLS[s.name ?? ''] ?? s.name ?? '', detail: s.content })),
    [steps, taskId],
  )

  useEffect(() => {
    bottom.current?.scrollIntoView({ behavior: 'smooth' })
  }, [turns.length, activity.length, busy])

  // Fin d'exécution : récupère la réponse, rafraîchit les données et ouvre le pipeline construit.
  useEffect(() => {
    if (!taskId || !status || status === 'running' || status === 'pending') return
    void (async () => {
      try {
        const [tasks, taskSteps] = await Promise.all([api.taskList(100), api.taskSteps(taskId)])
        const task = tasks.find((t) => t.id === taskId)
        const outputs = (task?.output as { outputs?: Record<string, string> } | null)?.outputs
        const answer = outputs ? (Object.values(outputs)[0] ?? '') : ''
        const opened = [...new Set(taskSteps.filter((s) => s.kind === 'tool_call' && s.name === 'open_in_studio').flatMap((s) => {
          try {
            const a = JSON.parse(s.content) as { pipeline?: string }
            return a.pipeline ? [a.pipeline] : []
          } catch {
            return []
          }
        }))]
        const touched = taskSteps.some((s) => s.kind === 'tool_call' && s.name && s.name in BUILD_TOOLS && s.name !== 'platform_overview' && s.name !== 'describe_pipeline')
        if (touched) await Promise.all([refreshAgents(), refreshPipelines()])
        const reply: Turn = status === 'succeeded' ? { role: 'assistant', content: answer || 'Terminé.', pipelines: opened } : { role: 'assistant', content: task?.error ?? (status === 'cancelled' ? 'Arrêté.' : 'Échec.'), error: status !== 'cancelled' }
        setSaved((s) => {
          const next = { ...s, turns: [...s.turns, reply] }
          localStorage.setItem(KEY, JSON.stringify(next))
          return next
        })
        if (opened.length > 0 && autoOpen) openPipeline(opened[opened.length - 1])
      } finally {
        setTaskId(null)
      }
    })()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [status, taskId])

  const openPipeline = async (nameOrId: string) => {
    const list = await api.pipelineList()
    const p = list.find((x) => x.id === nameOrId) ?? list.find((x) => x.name.toLowerCase() === nameOrId.toLowerCase())
    if (p) {
      await refreshPipelines()
      setPipelineId(p.id)
      setView('studio')
    }
  }

  const send = async () => {
    const message = text.trim()
    if (!message || busy) return
    setError(null)
    setText('')
    const history = turns.filter((t) => !t.error).map((t) => ({ role: t.role, content: t.content }))
    patch({ turns: [...turns, { role: 'user', content: message }] })
    try {
      const task = await api.assistantSend(provider, model, history, message)
      setTaskId(task.id)
    } catch (e) {
      setError(errorMessage(e))
    }
  }

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex flex-wrap items-center gap-3 border-b p-3">
        <div className="w-44">
          <SimpleSelect<LlmProvider> value={provider} onChange={(p) => patch({ provider: p, model: '' })} options={PROVIDERS} />
        </div>
        <div className="w-72">
          <ModelPicker provider={provider} value={model} onChange={(m) => patch({ model: m })} />
        </div>
        <label className="flex items-center gap-2 text-sm" title="Quand l’assistant a construit un pipeline, l’affiche directement dans le Studio">
          <Switch checked={autoOpen} onCheckedChange={(v) => patch({ autoOpen: v })} />
          Ouvrir le pipeline construit
        </label>
        <Button size="sm" variant="outline" className="ml-auto" disabled={busy || turns.length === 0} onClick={() => patch({ turns: [] })}>
          <Trash2 className="size-3.5" /> Nouvelle conversation
        </Button>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto p-4">
        <div className="mx-auto grid max-w-3xl gap-4">
          {turns.length === 0 && (
            <div className="grid gap-3 rounded-lg border p-4 text-sm">
              <div className="flex items-center gap-2 font-medium">
                <Hammer className="size-4" /> Assistant AgentForge
              </div>
              <p className="text-muted-foreground">
                Posez vos questions comme à un assistant de développement (fichiers du projet, commandes, recherche web), ou décrivez une équipe d’agents : l’assistant crée les agents, les skills et les liens, puis affiche le pipeline dans le Studio.
              </p>
              <div className="flex flex-wrap gap-2">
                {[
                  'Crée un pipeline qui rédige un article, le fait relire par un relecteur, et boucle jusqu’à ce qu’il soit approuvé.',
                  'Construis une équipe qui écrit du code, lance les tests et recommence jusqu’à ce que les tests passent.',
                  'Que contiennent mes pipelines actuels ?',
                ].map((s) => (
                  <button key={s} type="button" className="rounded-md border px-2 py-1 text-left text-xs hover:bg-accent/60" onClick={() => setText(s)}>
                    {s}
                  </button>
                ))}
              </div>
            </div>
          )}
          {turns.map((t, i) => (
            <div key={i} className="flex gap-3">
              <span className="mt-0.5 flex size-7 shrink-0 items-center justify-center rounded-lg bg-primary/15 text-primary">{t.role === 'user' ? <User className="size-4" /> : <Bot className="size-4" />}</span>
              <div className="min-w-0 flex-1">
                {t.error ? <pre className="rounded border border-red-500/40 bg-red-500/10 p-2 text-xs whitespace-pre-wrap text-red-200">{t.content}</pre> : <Markdown text={t.content} />}
                {t.pipelines && t.pipelines.length > 0 && (
                  <div className="mt-2 flex flex-wrap gap-2">
                    {t.pipelines.map((p) => (
                      <Button key={p} size="sm" variant="outline" onClick={() => void openPipeline(p)}>
                        <Workflow className="size-3.5" /> Ouvrir « {p} » dans le Studio
                      </Button>
                    ))}
                  </div>
                )}
              </div>
            </div>
          ))}
          {busy && (
            <div className="flex gap-3">
              <span className="mt-0.5 flex size-7 shrink-0 items-center justify-center rounded-lg bg-amber-500/15 text-amber-300">
                <Bot className="size-4 animate-pulse" />
              </span>
              <div className="grid min-w-0 flex-1 gap-1 text-xs text-muted-foreground">
                <span className="text-amber-300">L’assistant travaille…</span>
                {activity.slice(-8).map((a) => (
                  <span key={a.id} title={a.detail} className="truncate">
                    ▸ {a.label}
                    {BUILD_TOOLS[a.name] ? '' : ' (outil)'}
                  </span>
                ))}
                <div>
                  <Button size="xs" variant="destructive" onClick={() => taskId && void api.taskCancel(taskId)}>
                    <Square className="size-3" /> Arrêter
                  </Button>
                </div>
              </div>
            </div>
          )}
          <div ref={bottom} />
        </div>
      </div>

      <div className="border-t p-3">
        <div className="mx-auto grid max-w-3xl gap-2">
          {error && <p className="text-sm text-destructive">{error}</p>}
          {!model && <p className="text-xs text-amber-300">Choisissez un modèle ci-dessus pour commencer.</p>}
          <div className="flex gap-2">
            <Textarea
              rows={2}
              value={text}
              placeholder="Posez une question, ou décrivez le pipeline à construire… (Ctrl+Entrée pour envoyer)"
              onChange={(e) => setText(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
                  e.preventDefault()
                  void send()
                }
              }}
            />
            <Button className="self-end" disabled={busy || !text.trim() || !model} onClick={() => void send()}>
              <Send className="size-4" /> Envoyer
            </Button>
          </div>
        </div>
      </div>
    </div>
  )
}
