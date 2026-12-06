import { Bot, ChevronDown, ChevronRight, Hammer, PanelRight, Send, Share2, Sparkles, Square, User, Workflow, X } from 'lucide-react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'

import { Markdown } from '@/components/chat/Markdown'
import { SimpleSelect } from '@/components/SimpleSelect'
import { ModelPicker } from '@/components/studio/ModelPicker'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import { Textarea } from '@/components/ui/textarea'
import { api, errorMessage, type AssistantSession, type AssistantTurn, type SessionUsage, type SharedSession } from '@/lib/api'
import { SERVER_PROVIDERS } from '@/lib/providers'
import type { AgentStep, HumanRequest, LlmProvider } from '@/lib/types'
import { useAppStore } from '@/stores/app'
import { useAssistantQueue } from '@/stores/assistantQueue'
import { useLiveStore } from '@/stores/live'
import { useSession } from '@/stores/session'

import { ActionCard } from './ActionCard'
import { ApprovalCard } from './ApprovalCard'
import { approvalsFor, type AssistantMode } from './approvals'
import { BUILD_TOOLS, cardsFromSteps, READ_ONLY_TOOLS } from './cards'
import { COMMANDS, commandMessage, detectTrigger, filterMentionItems, insertMention, parseCommand, type Mention, type Trigger } from './composer'
import { MentionMenu } from './MentionMenu'
import { PipelinePreview } from './PipelinePreview'
import { previewTarget } from './preview'
import { SharedReader } from './SharedReader'
import { splitSuggestions } from './suggestions'
import { StatusBar } from './StatusBar'
import { importLegacyConversation, loadPrefs, savePrefs, type Prefs } from './legacy'
import { ModePicker } from './ModePicker'
import { SessionList } from './SessionList'
import { UndoButton } from './UndoButton'

/** Identifiant de l'agent virtuel : clé de son texte en cours d'écriture dans le store des exécutions. */
const ASSISTANT_AGENT_ID = 'platform-assistant'

/** Idées de départ : un clic remplit la zone de saisie. */
const TEMPLATES: { title: string; hint: string; prompt: string }[] = [
  { title: 'Rédaction + relecture', hint: 'Un rédacteur, un relecteur, on boucle jusqu’à l’approbation', prompt: 'Crée un pipeline qui rédige un article sur un sujet donné, le fait relire par un relecteur, et reboucle jusqu’à ce qu’il soit approuvé.' },
  { title: 'Code + tests en boucle', hint: 'Un développeur et un testeur, jusqu’à ce que les tests passent', prompt: 'Construis une équipe qui écrit du code, lance les tests et recommence jusqu’à ce que les tests passent.' },
  { title: 'Revue de code', hint: 'Analyse un changement et rend un verdict', prompt: 'Crée un pipeline de revue de code : un agent résume le changement, un relecteur sécurité et un relecteur qualité le vérifient en parallèle, puis un agent rédige le verdict.' },
  { title: 'Réponses sur mes documents', hint: 'Un agent qui répond avec ma base de connaissance', prompt: 'Crée un agent de support qui répond aux questions à partir de ma base de connaissance, avec un relecteur qui vérifie que la réponse cite bien ses sources.' },
  { title: 'Traiter une liste', hint: 'Même traitement pour chaque élément (tickets, fichiers…)', prompt: 'Construis un pipeline qui prend une liste d’éléments, traite chacun séparément avec un agent, puis un second agent consolide les résultats dans un rapport.' },
  { title: 'Avec validation humaine', hint: 'Je valide avant l’étape sensible', prompt: 'Crée un pipeline où un agent prépare un brouillon d’e-mail, puis s’arrête pour que je le valide avant l’envoi.' },
  { title: 'Veille et synthèse', hint: 'Recherche web puis synthèse', prompt: 'Crée un pipeline de veille : un agent cherche sur le web les nouveautés d’un sujet, un second les trie et rédige une synthèse de dix lignes.' },
  { title: 'Que contiennent mes pipelines ?', hint: 'Faire l’inventaire de l’existant', prompt: 'Que contiennent mes pipelines actuels ?' },
]

/** Pipelines que l'Assistant a ouverts dans le Studio pendant un tour, d'après ses étapes. */
function openedPipelines(steps: AgentStep[]): string[] {
  const names = steps
    .filter((s) => s.kind === 'tool_call' && s.name === 'open_in_studio')
    .flatMap((s) => {
      try {
        const a = JSON.parse(s.content) as { pipeline?: string }
        return a.pipeline ? [a.pipeline] : []
      } catch {
        return []
      }
    })
  return [...new Set(names)]
}

/** Ce qu'un tour passé a fait : cartes d'actions repliées et accès aux pipelines construits. */
function TurnActions({ taskId, onOpen }: { taskId: string; onOpen: (pipeline: string) => void }) {
  const [steps, setSteps] = useState<AgentStep[] | null>(null)
  const [open, setOpen] = useState(false)
  useEffect(() => {
    let cancelled = false
    void api.taskSteps(taskId).then((s) => !cancelled && setSteps(s)).catch(() => !cancelled && setSteps([]))
    return () => {
      cancelled = true
    }
  }, [taskId])
  const cards = useMemo(() => cardsFromSteps(steps ?? []), [steps])
  const pipelines = useMemo(() => openedPipelines(steps ?? []), [steps])
  return (
    <>
      {cards.length > 0 && (
        <div className="mt-2 rounded-md border bg-card/50 text-xs">
          <button type="button" className="flex w-full items-center gap-1.5 px-2 py-1 text-left text-muted-foreground hover:text-foreground" onClick={() => setOpen((o) => !o)}>
            {open ? <ChevronDown className="size-3" /> : <ChevronRight className="size-3" />}
            Ce que j’ai fait ({cards.length} action{cards.length > 1 ? 's' : ''})
          </button>
          {open && (
            <div className="grid gap-1 border-t p-1.5">
              {cards.map((c) => (
                <ActionCard key={c.id} card={c} />
              ))}
            </div>
          )}
        </div>
      )}
      {pipelines.length > 0 && (
        <div className="mt-2 flex flex-wrap gap-2">
          {pipelines.map((p) => (
            <Button key={p} size="sm" variant="outline" onClick={() => onOpen(p)}>
              <Workflow className="size-3.5" /> Ouvrir « {p} » dans le Studio
            </Button>
          ))}
        </div>
      )}
    </>
  )
}

/** Chat avec l'Assistant : conversations enregistrées côté serveur, texte et actions en direct. */
export function AssistantView() {
  const [prefs, setPrefs] = useState<Prefs>(loadPrefs)
  const [sessions, setSessions] = useState<AssistantSession[]>([])
  const [session, setSession] = useState<AssistantSession | null>(null)
  const [turns, setTurns] = useState<AssistantTurn[]>([])
  const [text, setText] = useState('')
  const queueStore = useAssistantQueue()
  const [sending, setSending] = useState(false)
  // Mode choisi avant que la conversation existe ; sans choix, le serveur décide (« Demander » en équipe).
  const [pendingMode, setPendingMode] = useState<AssistantMode | null>(null)
  const [approvals, setApprovals] = useState<HumanRequest[]>([])
  const approvalTick = useLiveStore((s) => s.approvalTick)
  // Zone de saisie : éléments joints avec @, menu de complétion, consommation de la conversation.
  const [mentions, setMentions] = useState<Mention[]>([])
  const [trigger, setTrigger] = useState<Trigger | null>(null)
  const [menuIndex, setMenuIndex] = useState(0)
  const [kbs, setKbs] = useState<{ id: string; name: string }[]>([])
  const [usage, setUsage] = useState<SessionUsage | null>(null)
  const input = useRef<HTMLTextAreaElement>(null)
  // Partage : conversations de collègues (lecture seule) et conversation de collègue ouverte.
  const inTeam = useSession((st) => st.serverUrl !== null)
  const [sharedList, setSharedList] = useState<SharedSession[]>([])
  const [viewingId, setViewingId] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [ready, setReady] = useState(false)
  const { agents, pipelines, refreshAgents, refreshPipelines, setPipelineId, setView } = useAppStore()
  const liveSteps = useLiveStore((s) => s.steps)
  const streams = useLiveStore((s) => s.streams)
  const bottom = useRef<HTMLDivElement>(null)

  const queue = queueStore.queues[session?.id ?? ''] ?? []
  const runningTask = session?.running_task ?? null
  const busy = runningTask !== null
  const provider = session?.provider ?? prefs.provider
  const model = session?.model ?? prefs.model
  const mode: AssistantMode | null = session?.mode ?? pendingMode

  const patchPrefs = (p: Partial<Prefs>) =>
    setPrefs((cur) => {
      const next = { ...cur, ...p }
      savePrefs(next)
      return next
    })

  const refreshList = useCallback(async () => {
    setSessions(await api.assistantSessionList())
    setSharedList(await api.assistantSessionSharedList().catch(() => []))
  }, [])
  const goneShared = useCallback(() => {
    setViewingId(null)
    void api.assistantSessionSharedList().then(setSharedList).catch(() => undefined)
  }, [])

  const openPipeline = async (nameOrId: string) => {
    const list = await api.pipelineList()
    const p = list.find((x) => x.id === nameOrId) ?? list.find((x) => x.name.toLowerCase() === nameOrId.toLowerCase())
    if (p) {
      await refreshPipelines()
      setPipelineId(p.id)
      setView('studio')
    }
  }

  /** Charge une conversation et la garde comme ouverte. */
  const open = useCallback(
    async (id: string) => {
      const got = await api.assistantSessionGet(id)
      setViewingId(null)
      setSession(got.session)
      setTurns(got.turns)
      setPrefs((cur) => {
        const next = { ...cur, active: id }
        savePrefs(next)
        return next
      })
    },
    [],
  )

  // Au premier affichage : reprise de l'ancienne conversation du navigateur, puis dernière conversation ouverte.
  useEffect(() => {
    void (async () => {
      try {
        // Un échec de l'import ne doit pas cacher les conversations déjà enregistrées.
        await importLegacyConversation().catch((e) => setError(errorMessage(e)))
        const list = await api.assistantSessionList()
        setSessions(list)
        setSharedList(await api.assistantSessionSharedList().catch(() => []))
        const wanted = list.find((s) => s.id === loadPrefs().active) ?? list[0]
        if (wanted) await open(wanted.id)
      } catch (e) {
        setError(errorMessage(e))
      } finally {
        setReady(true)
      }
    })()
  }, [open])

  // Étapes du tour en cours : celles déjà reçues avant l'ouverture de la page, plus celles qui arrivent en direct.
  const [earlier, setEarlier] = useState<AgentStep[]>([])
  useEffect(() => {
    setEarlier([])
    if (!runningTask) return
    let cancelled = false
    void api.taskSteps(runningTask).then((s) => !cancelled && setEarlier(s)).catch(() => undefined)
    return () => {
      cancelled = true
    }
  }, [runningTask])
  const cards = useMemo(() => {
    const byId = new Map<string, AgentStep>()
    for (const s of [...earlier.filter((x) => x.task_id === runningTask), ...liveSteps.filter((x) => x.task_id === runningTask)]) byId.set(s.id, s)
    return cardsFromSteps([...byId.values()])
  }, [earlier, liveSteps, runningTask])
  // Aperçu : le dernier pipeline cité par l'Assistant dans cette conversation, relu à chaque action qui modifie.
  // Rattaché à sa conversation : revenir sur une conversation en cours retrouve son aperçu, en changer ne le garde pas.
  const [preview, setPreview] = useState<{ sessionId: string | null; name: string } | null>(null)
  const [previewOpen, setPreviewOpen] = useState(true)
  const target = useMemo(() => previewTarget(cards), [cards])
  useEffect(() => {
    if (target) setPreview({ sessionId: session?.id ?? null, name: target })
  }, [target, session?.id])
  const previewName = preview && preview.sessionId === (session?.id ?? null) ? preview.name : null
  const previewTick = cards.filter((c) => c.result !== null && !READ_ONLY_TOOLS.has(c.name)).length + (runningTask ? 0 : 1000)
  // Demandes d'accord du tour en cours (mode « Demander ») : relues à chaque événement, et par sécurité toutes les secondes.
  useEffect(() => {
    if (!runningTask) {
      setApprovals([])
      return
    }
    let cancelled = false
    const load = () => void api.humanPending().then((p) => !cancelled && setApprovals(approvalsFor(p, runningTask))).catch(() => undefined)
    load()
    const timer = window.setInterval(load, 1000)
    return () => {
      cancelled = true
      window.clearInterval(timer)
    }
  }, [runningTask, approvalTick])
  // Consommation et contexte : relus à chaque changement de conversation ou de tour, et pendant un tour.
  useEffect(() => {
    if (!session?.id) {
      setUsage(null)
      return
    }
    let cancelled = false
    const load = () => void api.assistantSessionUsage(session.id).then((u) => !cancelled && setUsage(u)).catch(() => undefined)
    load()
    const timer = runningTask ? window.setInterval(load, 3000) : undefined
    return () => {
      cancelled = true
      if (timer) window.clearInterval(timer)
    }
  }, [session?.id, runningTask, turns.length])
  const streamed = runningTask ? (streams[`${runningTask}|${ASSISTANT_AGENT_ID}`] ?? '') : ''

  // Fin d'un tour : agents et pipelines à relire s'il a construit quelque chose, et ouverture du résultat.
  const afterTurn = useCallback(
    async (taskId: string) => {
      try {
        const taskSteps = await api.taskSteps(taskId)
        if (taskSteps.some((s) => s.kind === 'tool_call' && s.name && s.name in BUILD_TOOLS && !READ_ONLY_TOOLS.has(s.name))) await Promise.all([refreshAgents(), refreshPipelines()])
        const opened = openedPipelines(taskSteps)
        if (opened.length > 0 && loadPrefs().autoOpen) await openPipeline(opened[opened.length - 1])
      } catch {
        /* la conversation reste utilisable sans ces rafraîchissements */
      }
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [],
  )

  // Tant qu'un tour tourne : on relit la conversation, jusqu'à ce que le serveur ait enregistré la réponse.
  const sessionId = session?.id
  useEffect(() => {
    if (!sessionId || !runningTask) return
    let cancelled = false
    const tick = async () => {
      try {
        const got = await api.assistantSessionGet(sessionId)
        if (cancelled) return
        setTurns(got.turns)
        if (got.session.running_task !== runningTask) {
          setSession(got.session)
          void refreshList()
          void afterTurn(runningTask)
        }
      } catch {
        /* la prochaine relecture réessaie */
      }
    }
    const timer = window.setInterval(() => void tick(), 700)
    return () => {
      cancelled = true
      window.clearInterval(timer)
    }
  }, [sessionId, runningTask, afterTurn, refreshList])

  useEffect(() => {
    bottom.current?.scrollIntoView({ behavior: 'smooth' })
  }, [turns.length, cards.length, busy, queue.length, streamed.length])

  const menuItems = useMemo(() => {
    if (!trigger) return []
    if (trigger.kind === '/') return filterMentionItems(trigger.query, COMMANDS.map((c) => ({ label: c.name, hint: c.hint, key: `/${c.name}`, mention: null as Mention | null })))
    const all = [
      ...agents.map((a) => ({ label: a.name, hint: 'agent', key: `agent:${a.id}`, mention: { kind: 'agent', id: a.id, label: a.name } as Mention })),
      ...pipelines.map((p) => ({ label: p.name, hint: 'pipeline', key: `pipeline:${p.id}`, mention: { kind: 'pipeline', id: p.id, label: p.name } as Mention })),
      ...kbs.map((k) => ({ label: k.name, hint: 'base de connaissance', key: `kb:${k.id}`, mention: { kind: 'kb', id: k.id, label: k.name } as Mention })),
    ]
    return filterMentionItems(trigger.query, all)
  }, [trigger, agents, pipelines, kbs])

  const onType = (value: string, caret: number) => {
    setText(value)
    const t = detectTrigger(value, caret)
    setTrigger(t)
    setMenuIndex(0)
    if (t?.kind === '@' && kbs.length === 0) void api.kbList().then((l) => setKbs(l.map((k) => ({ id: k.id, name: k.name })))).catch(() => undefined)
  }

  const pick = (i: number) => {
    const item = menuItems[i]
    if (!item || !trigger) return
    const caret = input.current?.selectionStart ?? text.length
    if (trigger.kind === '/') {
      setText(`/${item.label} `)
    } else if (item.mention) {
      const next = insertMention(text, trigger, caret, item.label)
      setText(next.text)
      const m = item.mention
      setMentions((cur) => (cur.some((x) => x.kind === m.kind && x.id === m.id) ? cur : [...cur, m]))
      window.setTimeout(() => input.current?.setSelectionRange(next.caret, next.caret), 0)
    }
    setTrigger(null)
    input.current?.focus()
  }

  const send = async (override?: string) => {
    let message = (override ?? text).trim()
    if (!message || !model) return
    // Éléments joints : seuls ceux dont le nom est encore dans le texte. Les messages mis en file ou suggérés n'en ont pas.
    const attached = override === undefined ? mentions.filter((m) => message.includes(`@${m.label}`)) : []
    if (override === undefined) {
      const cmd = parseCommand(message)
      if (cmd) {
        const r = commandMessage(cmd.command, attached, cmd.arg)
        if (!r.ok) return setError(r.help)
        message = r.text
      }
      setText('')
      setMentions([])
      setTrigger(null)
    }
    // Un tour est en cours : le message attend son tour.
    if (busy || sending) return queueStore.push(session?.id ?? '', message)
    setError(null)
    setSending(true)
    try {
      let current = session
      if (!current) {
        current = await api.assistantSessionCreate(provider, model, pendingMode ?? undefined)
        setSession(current)
        patchPrefs({ active: current.id })
      }
      // Le message s'affiche tout de suite ; le serveur peut mettre du temps à préparer résumé et pièces jointes.
      const shown: AssistantTurn = { id: `envoi-${Date.now()}`, session_id: current.id, seq: 0, role: 'user', content: message, task_id: null, error: false, undone: false, changes: 0, created_at: new Date().toISOString() }
      setTurns((t) => [...t, shown])
      await api.assistantSend(current.id, message, attached)
      const got = await api.assistantSessionGet(current.id)
      setSession(got.session)
      setTurns(got.turns)
      void refreshList()
    } catch (e) {
      setError(errorMessage(e))
      if (session?.id) void api.assistantSessionGet(session.id).then((g) => setTurns(g.turns)).catch(() => undefined)
      // Le message n'est pas perdu : il revient dans la zone de saisie.
      setText((t) => (t.trim() ? `${t}
${message}` : message))
      setMentions(attached)
    } finally {
      setSending(false)
    }
  }

  // Le tour est fini : on envoie le premier message mis en file.
  useEffect(() => {
    if (!ready || busy || sending || queue.length === 0) return
    const next = queueStore.shift(session?.id ?? '')
    if (next !== undefined) void send(next)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ready, busy, sending, queue.length, session?.id])

  const changeModel = async (patch: { provider?: LlmProvider; model?: string }) => {
    patchPrefs(patch)
    if (!session) return
    try {
      setSession(await api.assistantSessionUpdate(session.id, patch))
    } catch (e) {
      setError(errorMessage(e))
    }
  }

  const changeMode = async (next: AssistantMode) => {
    if (!session) return setPendingMode(next)
    try {
      setSession(await api.assistantSessionUpdate(session.id, { mode: next }))
    } catch (e) {
      setError(errorMessage(e))
    }
  }

  const answer = async (id: string, text: string) => {
    try {
      await api.humanAnswer(id, text)
      setApprovals((a) => a.filter((r) => r.id !== id))
    } catch (e) {
      setError(errorMessage(e))
    }
  }

  const startNew = () => {
    setViewingId(null)
    setSession(null)
    setTurns([])
    setError(null)
    patchPrefs({ active: null })
  }

  const lastAssistant = [...turns].reverse().find((t) => t.role === 'assistant')

  return (
    <div className="flex h-full min-h-0">
      <SessionList
        sessions={sessions}
        activeId={viewingId ? null : (session?.id ?? null)}
        shared={sharedList}
        sharedActiveId={viewingId}
        onSelectShared={setViewingId}
        onSelect={(id) => void open(id).catch((e) => setError(errorMessage(e)))}
        onNew={startNew}
        onRename={(id, title) =>
          void api
            .assistantSessionUpdate(id, { title })
            .then((s) => {
              setSessions((l) => l.map((x) => (x.id === id ? s : x)))
              if (session?.id === id) setSession(s)
            })
            .catch((e) => setError(errorMessage(e)))
        }
        onDelete={async (id) => {
          await api.assistantSessionDelete(id)
          const list = await api.assistantSessionList()
          setSessions(list)
          if (session?.id === id) {
            if (list[0]) await open(list[0].id)
            else startNew()
          }
        }}
      />
      {viewingId ? (
        <SharedReader
          sessionId={viewingId}
          onGone={goneShared}
          onForked={(copy) => {
            void refreshList()
            void open(copy.id).catch((e) => setError(errorMessage(e)))
          }}
        />
      ) : (
      <div className="flex min-w-0 flex-1 flex-col">
        <div className="flex flex-wrap items-center gap-3 border-b p-3">
          <div className="w-44">
            <SimpleSelect<LlmProvider> value={provider} onChange={(p) => void changeModel({ provider: p, model: '' })} options={SERVER_PROVIDERS} />
          </div>
          <div className="w-72">
            <ModelPicker provider={provider} value={model} onChange={(m) => void changeModel({ model: m })} />
          </div>
          <ModePicker value={mode} onChange={(m) => void changeMode(m)} />
          <label className="flex items-center gap-2 text-sm" title="Quand l’assistant a construit un pipeline, l’affiche directement dans le Studio">
            <Switch checked={prefs.autoOpen} onCheckedChange={(v) => patchPrefs({ autoOpen: v })} />
            Ouvrir le pipeline construit
          </label>
          {previewName && (
            <Button size="sm" variant="outline" onClick={() => setPreviewOpen((o) => !o)} title={previewOpen ? 'Masquer l’aperçu du pipeline' : 'Afficher l’aperçu du pipeline'}>
              <PanelRight className="size-3.5" /> Aperçu
            </Button>
          )}
          {inTeam && session && (
            <Button
              size="sm"
              variant={session.shared ? 'default' : 'outline'}
              title={session.shared ? 'Vos collègues peuvent lire cette conversation. Cliquez pour arrêter le partage.' : 'Laisser vos collègues lire cette conversation (lecture seule)'}
              onClick={() =>
                void api
                  .assistantSessionShare(session.id, !session.shared)
                  .then((s) => {
                    setSession(s)
                    setSessions((l) => l.map((x) => (x.id === s.id ? s : x)))
                  })
                  .catch((e) => setError(errorMessage(e)))
              }
            >
              <Share2 className="size-3.5" /> {session.shared ? 'Partagée' : 'Partager'}
            </Button>
          )}
        </div>

        <div className="min-h-0 flex-1 overflow-y-auto p-4">
          <div className="mx-auto grid max-w-3xl gap-4">
            {turns.length === 0 && !busy && (
              <div className="grid gap-3 rounded-lg border p-4 text-sm">
                <div className="flex items-center gap-2 font-medium">
                  <Hammer className="size-4" /> Assistant AgentForge
                </div>
                <p className="text-muted-foreground">
                  Posez vos questions comme à un assistant de développement (fichiers du projet, commandes, recherche web), ou décrivez une équipe d’agents : l’assistant crée les agents, les skills et les liens, puis affiche le pipeline dans le Studio.
                </p>
                <p className="text-xs text-muted-foreground">Pas d’idée précise ? Partez d’un modèle : il remplit la zone de saisie, vous pouvez l’adapter avant d’envoyer. Si votre demande est floue, l’assistant vous posera quelques questions avant de construire.</p>
                <div className="grid gap-2 sm:grid-cols-2">
                  {TEMPLATES.map((t) => (
                    <button key={t.title} type="button" className="rounded-md border p-2 text-left hover:bg-accent/60" onClick={() => setText(t.prompt)}>
                      <div className="flex items-center gap-1.5 text-xs font-medium">
                        <Sparkles className="size-3 text-primary" /> {t.title}
                      </div>
                      <div className="mt-0.5 text-[11px] text-muted-foreground">{t.hint}</div>
                    </button>
                  ))}
                </div>
              </div>
            )}
            {turns.map((t) => (
              <div key={t.id} className="flex gap-3" data-testid={`assistant-turn-${t.role}`}>
                <span className="mt-0.5 flex size-7 shrink-0 items-center justify-center rounded-lg bg-primary/15 text-primary">{t.role === 'user' ? <User className="size-4" /> : <Bot className="size-4" />}</span>
                <div className="min-w-0 flex-1">
                  {t.error ? <pre className="rounded border border-state-error/40 bg-state-error/10 p-2 text-xs whitespace-pre-wrap text-state-error">{t.content}</pre> : <Markdown text={splitSuggestions(t.content).text} />}
                  {t.role === 'assistant' && t.task_id && <TurnActions taskId={t.task_id} onOpen={(p) => void openPipeline(p)} />}
                  {t.role === 'assistant' && t.changes > 0 && session && (
                    <UndoButton
                      sessionId={session.id}
                      turnId={t.id}
                      count={t.changes}
                      undone={t.undone}
                      disabled={busy}
                      onDone={() => {
                        void Promise.all([refreshAgents(), refreshPipelines()])
                        void api.assistantSessionGet(session.id).then((g) => setTurns(g.turns))
                      }}
                    />
                  )}
                  {t.id === lastAssistant?.id && !t.error && !busy && splitSuggestions(t.content).suggestions.length > 0 && (
                    <div className="mt-2 grid gap-1.5">
                      <span className="text-[11px] text-muted-foreground">Pour aller plus loin :</span>
                      <div className="flex flex-wrap gap-2">
                        {splitSuggestions(t.content).suggestions.map((s) => (
                          <button key={s} type="button" disabled={!model} className="rounded-full border border-primary/40 px-3 py-1 text-left text-xs hover:bg-primary/10 disabled:opacity-50" title="Envoyer cette demande" onClick={() => void send(s)}>
                            {s}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}
                </div>
              </div>
            ))}
            {busy && (
              <div className="flex gap-3" data-testid="assistant-working">
                <span className="mt-0.5 flex size-7 shrink-0 items-center justify-center rounded-lg bg-state-waiting/15 text-state-waiting">
                  <Bot className="size-4 animate-pulse" />
                </span>
                <div className="grid min-w-0 flex-1 gap-1.5 text-xs">
                  <span className="text-state-waiting">L’assistant travaille…</span>
                  {cards.map((c) => (
                    <ActionCard key={c.id} card={c} />
                  ))}
                  {approvals.map((r) => (
                    <ApprovalCard
                      key={r.id}
                      request={r}
                      onAnswer={(text) => void answer(r.id, text)}
                      onAllowAll={() =>
                        void (async () => {
                          if (session) setSession(await api.assistantSessionUpdate(session.id, { mode: 'auto' }))
                          await answer(r.id, 'approve')
                        })().catch((e) => setError(errorMessage(e)))
                      }
                    />
                  ))}
                  {streamed && (
                    <div className="text-sm" data-testid="assistant-stream">
                      <Markdown text={splitSuggestions(streamed).text} />
                    </div>
                  )}
                  <div>
                    <Button size="xs" variant="destructive" onClick={() => runningTask && void api.taskCancel(runningTask).catch((e) => setError(errorMessage(e)))}>
                      <Square className="size-3" /> Arrêter
                    </Button>
                  </div>
                </div>
              </div>
            )}
            {queue.map((q, i) => (
              <div key={`${i}-${q}`} className="flex gap-3 opacity-60" data-testid="assistant-queued">
                <span className="mt-0.5 flex size-7 shrink-0 items-center justify-center rounded-lg bg-primary/15 text-primary">
                  <User className="size-4" />
                </span>
                <div className="min-w-0 flex-1 text-sm">
                  <div className="whitespace-pre-wrap">{q}</div>
                  <button type="button" className="mt-0.5 flex items-center gap-1 text-[11px] text-muted-foreground hover:text-foreground" onClick={() => queueStore.remove(session?.id ?? '', i)}>
                    <X className="size-3" /> En file d’attente — retirer
                  </button>
                </div>
              </div>
            ))}
            <div ref={bottom} />
          </div>
        </div>

        <div className="border-t p-3">
          <div className="mx-auto grid max-w-3xl gap-2">
            {error && <p className="text-sm text-destructive">{error}</p>}
            {!model && <p className="text-xs text-state-waiting">Choisissez un modèle ci-dessus pour commencer.</p>}
            {mode === 'plan' && <p className="text-xs text-muted-foreground">Mode plan : l’Assistant décrit ce qu’il ferait, sans rien modifier. Passez en « Demander » ou « Accepter » pour qu’il agisse.</p>}
            {trigger && menuItems.length > 0 && <MentionMenu items={menuItems} index={menuIndex} onPick={pick} />}
            {mentions.length > 0 && (
              <div className="flex flex-wrap gap-1.5" data-testid="mention-chips">
                {mentions.map((m) => (
                  <span key={`${m.kind}:${m.id}`} className="flex items-center gap-1 rounded-full border border-primary/40 px-2 py-0.5 text-xs">
                    @{m.label}
                    <button type="button" aria-label={`Retirer ${m.label}`} className="text-muted-foreground hover:text-foreground" onClick={() => setMentions((cur) => cur.filter((x) => x !== m))}>
                      <X className="size-3" />
                    </button>
                  </span>
                ))}
              </div>
            )}
            <div className="flex gap-2">
              <Textarea
                ref={input}
                rows={2}
                value={text}
                placeholder={busy ? 'L’assistant travaille : votre message partira à la fin de son tour…' : 'Posez une question, ou décrivez le pipeline à construire… (@ pour joindre un agent, un pipeline ou une base, / pour une commande)'}
                onChange={(e) => onType(e.target.value, e.target.selectionStart)}
                onKeyDown={(e) => {
                  if (trigger && menuItems.length > 0) {
                    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
                      e.preventDefault()
                      setMenuIndex((i) => (i + (e.key === 'ArrowDown' ? 1 : menuItems.length - 1)) % menuItems.length)
                      return
                    }
                    if (e.key === 'Enter' || e.key === 'Tab') {
                      e.preventDefault()
                      pick(menuIndex)
                      return
                    }
                    if (e.key === 'Escape') return setTrigger(null)
                  }
                  if (e.key === 'Enter' && !e.shiftKey) {
                    e.preventDefault()
                    void send()
                  }
                }}
              />
              <Button className="self-end" disabled={!text.trim() || !model} onClick={() => void send()}>
                <Send className="size-4" /> {busy ? 'Mettre en file' : 'Envoyer'}
              </Button>
            </div>
          </div>
        </div>
        <StatusBar model={model} mode={mode} usage={usage} />
      </div>
      )}
      {!viewingId && previewName && previewOpen && <PipelinePreview target={previewName} refreshKey={previewTick} onOpen={(p) => void openPipeline(p)} onClose={() => setPreviewOpen(false)} />}
    </div>
  )
}
