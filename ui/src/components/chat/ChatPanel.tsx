import { Bot, Check, Copy, Download, FileText, Filter, Pencil, PanelRightClose, PanelRightOpen, Plus, RefreshCw, Send, Share2, Square, ThumbsDown, ThumbsUp, Trash2, User, X } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'

import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Textarea } from '@/components/ui/textarea'
import { api, errorMessage, type SharedKbConversation } from '@/lib/api'
import type { Citation, KnowledgeBase } from '@/lib/types'
import { cn } from '@/lib/utils'
import { useSession } from '@/stores/session'

import { keepRecent, regenerateSource, setFeedback, toMarkdown, truncateForEdit, type ChatMsg as Msg } from './chat'
import { KbSharedReader } from './KbSharedReader'
import { Markdown } from './Markdown'

/** Une conversation enregistrée (sans son contenu tant qu'elle n'est pas ouverte). */
interface Conversation {
  id: string
  title: string
  updated: number
  shared: boolean
}

const MAX_CONVERSATIONS = 30

function parseMsgs(data: string): Msg[] {
  try {
    const v = JSON.parse(data) as { msgs?: Msg[] }
    return Array.isArray(v.msgs) ? v.msgs : []
  } catch {
    return []
  }
}

const toConversation = (c: { id: string; title: string; updated_at: string; shared: boolean }): Conversation => ({ id: c.id, title: c.title, updated: Date.parse(c.updated_at) || Date.now(), shared: c.shared })

/** Réglage mémorisé par agent dans le navigateur (bases choisies, précision renforcée). */
function remembered<T>(key: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(key)
    return raw === null ? fallback : (JSON.parse(raw) as T)
  } catch {
    return fallback
  }
}
const remember = (key: string, value: unknown) => {
  try {
    localStorage.setItem(key, JSON.stringify(value))
  } catch {
    /* stockage indisponible : le réglage vaut pour cette session seulement */
  }
}

export function ChatPanel({ agentId, agentName }: { agentId: string; agentName: string }) {
  const inTeam = useSession((st) => st.serverUrl !== null)
  const [msgs, setMsgs] = useState<Msg[]>([])
  const [input, setInput] = useState('')
  const [busy, setBusy] = useState(false)
  const [focus, setFocus] = useState<{ msg: number; n: number } | null>(null)
  const bottom = useRef<HTMLDivElement>(null)

  const [files, setFiles] = useState<string[]>([])
  const [selected, setSelected] = useState<string[]>([])
  const [pickerOpen, setPickerOpen] = useState(false)
  const [fileQuery, setFileQuery] = useState('')
  // Bases interrogées : toutes celles de l'agent par défaut ; le choix est mémorisé par agent.
  const [kbs, setKbs] = useState<KnowledgeBase[]>([])
  const [kbChoice, setKbChoice] = useState<string[]>([])
  const [rerank, setRerank] = useState(false)
  const [kbPickerOpen, setKbPickerOpen] = useState(false)
  // Conversations enregistrées côté application ; la plus récente en premier.
  const [convs, setConvs] = useState<Conversation[]>([])
  const [sharedConvs, setSharedConvs] = useState<SharedKbConversation[]>([])
  const [currentId, setCurrentId] = useState<string | null>(null)
  const [reader, setReader] = useState<{ id: string; owner: string } | null>(null)
  const [notice, setNotice] = useState<string | null>(null)
  const currentRef = useRef<string | null>(null)
  const msgsRef = useRef<Msg[]>([])
  msgsRef.current = msgs
  const requestRef = useRef<string | null>(null)
  // Agent affiché maintenant : une réponse ou une sauvegarde qui revient après un changement d'agent est ignorée.
  const agentRef = useRef(agentId)
  agentRef.current = agentId
  // Les sauvegardes passent l'une après l'autre : pas de doublon, pas d'écrasement.
  const saveQueue = useRef<Promise<void>>(Promise.resolve())
  const stoppedRef = useRef(false)
  const current = convs.find((c) => c.id === currentId)

  const loadConvs = async () => {
    try {
      const list = await api.kbConvList(agentId)
      setConvs(keepRecent(list.map(toConversation), MAX_CONVERSATIONS))
    } catch {
      setConvs([])
    }
    if (inTeam) setSharedConvs(await api.kbConvSharedList(agentId).catch(() => []))
  }
  useEffect(() => {
    let cancelled = false
    setConvs([])
    setSharedConvs([])
    void (async () => {
      // L'ancien historique (réglage) est repris une fois, en application locale seulement.
      await api.kbConvImportLegacy(agentId).catch(() => 0)
      if (!cancelled) await loadConvs()
    })()
    return () => {
      cancelled = true
    }
  }, [agentId, inTeam])
  const startNew = () => {
    currentRef.current = null
    setCurrentId(null)
    setReader(null)
    setMsgs([])
    setFocus(null)
    setNotice(null)
  }
  const openConversation = async (id: string) => {
    if (busy) return
    try {
      const conv = await api.kbConvGet(id)
      currentRef.current = id
      setCurrentId(id)
      setReader(null)
      setMsgs(parseMsgs(conv.data))
      setFocus(null)
      setNotice(null)
    } catch (e) {
      setNotice(errorMessage(e))
    }
  }
  const openShared = async (id: string) => {
    if (busy) return
    try {
      const view = await api.kbConvSharedGet(id)
      currentRef.current = null
      setCurrentId(null)
      setReader({ id, owner: view.owner_name })
      setMsgs(parseMsgs(view.conversation.data))
      setFocus(null)
      setNotice(null)
    } catch (e) {
      setNotice(errorMessage(e))
      void loadConvs()
    }
  }
  const forkShared = async () => {
    if (!reader) return
    try {
      const copy = await api.kbConvFork(reader.id)
      await loadConvs()
      await openConversation(copy.id)
    } catch (e) {
      setNotice(errorMessage(e))
    }
  }
  const saveNow = async () => {
    const agent = agentRef.current
    const startId = currentRef.current
    const list = msgsRef.current.filter((m) => m.content || m.error)
    const firstQuestion = list.find((m) => m.role === 'user')
    if (!firstQuestion) return
    const stored = list.map((m) => (m.citations ? { ...m, citations: m.citations.map((c) => ({ ...c, snippet: c.snippet.slice(0, 600) })) } : m))
    const title = firstQuestion.content.slice(0, 70)
    try {
      // Conversation supprimée ailleurs ou sortie de l'historique : on en recrée une au lieu de bloquer.
      const saved = await api.kbConvSave(agent, startId, title, { msgs: stored }).catch(() => (startId ? api.kbConvSave(agent, null, title, { msgs: stored }) : Promise.reject(new Error('enregistrement impossible'))))
      if (agentRef.current !== agent || currentRef.current !== startId) return // l'utilisateur est passé à autre chose
      currentRef.current = saved.id
      setCurrentId(saved.id)
      setConvs((prev) => keepRecent([toConversation(saved), ...prev.filter((x) => x.id !== saved.id)], MAX_CONVERSATIONS))
    } catch (e) {
      if (agentRef.current === agent) setNotice(`Conversation non enregistrée : ${errorMessage(e)}`)
    }
  }
  const saveCurrent = () => {
    saveQueue.current = saveQueue.current.then(saveNow, saveNow)
    return saveQueue.current
  }
  const deleteCurrent = async () => {
    if (currentId) {
      await api.kbConvDelete(currentId).catch((e) => setNotice(errorMessage(e)))
      setConvs((prev) => prev.filter((x) => x.id !== currentId))
    }
    startNew()
  }
  const toggleShare = async () => {
    if (!currentId || !current) return
    try {
      const saved = await api.kbConvShare(currentId, !current.shared)
      setConvs((prev) => prev.map((x) => (x.id === saved.id ? toConversation(saved) : x)))
    } catch (e) {
      setNotice(errorMessage(e))
    }
  }
  const exportMarkdown = () => {
    const title = current?.title ?? msgs.find((m) => m.role === 'user')?.content.slice(0, 70) ?? ''
    const blob = new Blob([toMarkdown(title, agentName, msgs)], { type: 'text/markdown;charset=utf-8' })
    const url = URL.createObjectURL(blob)
    const a = document.createElement('a')
    a.href = url
    a.download = `${(title || 'conversation').replace(/[^\p{L}\p{N}]+/gu, '-').replace(/^-|-$/g, '').slice(0, 50) || 'conversation'}.md`
    a.click()
    URL.revokeObjectURL(url)
  }
  const [copied, setCopied] = useState<number | null>(null)
  const copyAnswer = async (i: number) => {
    try {
      await navigator.clipboard.writeText(msgs[i].content)
      setCopied(i)
      setTimeout(() => setCopied((c) => (c === i ? null : c)), 1500)
    } catch {
      setNotice('Copie impossible : le presse-papiers est indisponible.')
    }
  }
  const rate = (i: number, value: 'up' | 'down') => {
    setMsgs((prev) => setFeedback(prev, i, value))
    setTimeout(() => void saveCurrent(), 0)
  }

  useEffect(() => {
    startNew()
    setSelected([])
    setPickerOpen(false)
    setKbPickerOpen(false)
    setBusy(false)
    setKbs([])
    setKbChoice(remembered<string[]>(`chat_kbs:${agentId}`, []))
    setRerank(remembered<boolean>(`chat_rerank:${agentId}`, false))
    let cancelled = false
    void api.chatFiles(agentId).then((f) => !cancelled && setFiles(f)).catch(() => !cancelled && setFiles([]))
    void api.kbListForAgent(agentId).then((k) => !cancelled && setKbs(k)).catch(() => !cancelled && setKbs([]))
    return () => {
      cancelled = true
      // Changer d'agent (ou quitter) pendant une réponse l'arrête : pas de jetons dépensés pour rien.
      if (requestRef.current) void api.chatCancel(requestRef.current).catch(() => undefined)
      requestRef.current = null
    }
  }, [agentId])
  useEffect(() => {
    bottom.current?.scrollIntoView({ block: 'end' })
  }, [msgs])
  // Une base retirée de l'agent ne reste pas cochée.
  const activeKbs = kbChoice.filter((id) => kbs.some((k) => k.id === id))
  const chooseKbs = (next: string[]) => {
    setKbChoice(next)
    remember(`chat_kbs:${agentId}`, next)
  }

  const patchLast = (fn: (m: Msg) => Msg) => setMsgs((prev) => prev.map((m, i) => (i === prev.length - 1 ? fn(m) : m)))

  const [openError, setOpenError] = useState<string | null>(null)
  const [panelOpen, setPanelOpen] = useState(false)
  // Message dont le panneau montre les sources : celui de la dernière citation cliquée, sinon la dernière réponse sourcée.
  const lastSourced = (() => {
    for (let i = msgs.length - 1; i >= 0; i--) if (msgs[i].citations?.length) return i
    return -1
  })()
  const panelMsg = focus && msgs[focus.msg]?.citations?.length ? focus.msg : lastSourced
  const panelCitations = panelMsg >= 0 ? (msgs[panelMsg].citations ?? []) : []
  const [expanded, setExpanded] = useState<Set<string>>(new Set())
  const toggleExpanded = (k: string) =>
    setExpanded((prev) => {
      const next = new Set(prev)
      if (!next.delete(k)) next.add(k)
      return next
    })
  const openSource = async (c: Citation, reveal: boolean) => {
    setOpenError(null)
    try {
      await api.kbOpenSource(c.kb_id, c.path, reveal)
    } catch (e) {
      setOpenError(errorMessage(e))
    }
  }

  const send = () => {
    const question = input.trim()
    if (!question || busy || reader) return
    setInput('')
    void ask(question, msgs, false)
  }

  /** Repose la dernière question en remplaçant la réponse ; `wide` : 25 extraits au lieu de 10. */
  const regenerate = (wide: boolean) => {
    if (busy || reader) return
    const source = regenerateSource(msgs)
    if (source) void ask(source.question, source.msgs, wide)
  }

  /** Modifier une question envoyée : elle revient dans la zone de saisie, la suite de la conversation est retirée. */
  const editQuestion = (index: number) => {
    if (busy || reader) return
    const edit = truncateForEdit(msgs, index)
    if (!edit) return
    setMsgs(edit.msgs)
    setInput(edit.question)
    setFocus(null)
  }

  const stop = () => {
    stoppedRef.current = true
    if (requestRef.current) void api.chatCancel(requestRef.current).catch(() => undefined)
  }

  const ask = async (question: string, before: Msg[], wide: boolean) => {
    const history = before.filter((m) => !m.error).map((m) => ({ role: m.role, content: m.content }))
    const agent = agentId
    const requestId = crypto.randomUUID()
    requestRef.current = requestId
    stoppedRef.current = false
    setBusy(true)
    setNotice(null)
    setMsgs([...before, { role: 'user', content: question }, { role: 'assistant', content: '' }])
    const live = () => agentRef.current === agent
    try {
      await api.chatSend(agentId, history, question, (e) => {
        if (!live()) return
        if (e.type === 'rewritten') patchLast((m) => ({ ...m, rewritten: e.query }))
        else if (e.type === 'sources') patchLast((m) => ({ ...m, citations: e.citations }))
        else if (e.type === 'delta') patchLast((m) => ({ ...m, content: m.content + e.text }))
        else if (e.type === 'error') patchLast((m) => ({ ...m, error: e.message }))
      }, { files: selected, wide, kbs: activeKbs, rerank, requestId })
      if (live() && stoppedRef.current) patchLast((m) => (m.content ? m : { ...m, error: 'Réponse arrêtée.' }))
    } catch (e) {
      if (live()) patchLast((m) => ({ ...m, error: errorMessage(e) }))
    } finally {
      // Si l'agent a changé entre-temps, l'écran appartient à un autre agent : on n'y touche plus.
      if (agentRef.current === agent) {
        requestRef.current = null
        setBusy(false)
        // L'état n'est à jour qu'après le rendu : on enregistre au tour suivant.
        setTimeout(() => void saveCurrent(), 0)
      }
    }
  }

  return (
    <div className="flex h-full min-h-0">
    <div className="flex h-full min-h-0 min-w-0 flex-1 flex-col">
      <div className="flex items-center gap-2 border-b px-4 py-2 text-xs">
        <select
          className="h-8 min-w-0 max-w-sm flex-1 rounded-md border bg-background px-2"
          value={reader ? `shared:${reader.id}` : (currentId ?? '')}
          disabled={busy}
          onChange={(e) => {
            const v = e.target.value
            if (!v) startNew()
            else if (v.startsWith('shared:')) void openShared(v.slice(7))
            else void openConversation(v)
          }}
          aria-label="Conversations précédentes"
        >
          <option value="">{convs.length === 0 ? 'Nouvelle conversation' : `Nouvelle conversation (${convs.length} enregistrée${convs.length > 1 ? 's' : ''})`}</option>
          {convs.map((x) => (
            <option key={x.id} value={x.id}>
              {new Date(x.updated).toLocaleString('fr-FR', { day: '2-digit', month: '2-digit', hour: '2-digit', minute: '2-digit' })} — {x.title}
            </option>
          ))}
          {sharedConvs.length > 0 && (
            <optgroup label="Partagées avec moi">
              {sharedConvs.map((x) => (
                <option key={x.conversation.id} value={`shared:${x.conversation.id}`}>
                  {x.owner_name} — {x.conversation.title}
                </option>
              ))}
            </optgroup>
          )}
        </select>
        <Button type="button" size="sm" variant="outline" disabled={busy || msgs.length === 0} onClick={startNew}>
          <Plus className="size-3.5" /> Nouvelle
        </Button>
        <Button type="button" size="sm" variant={panelOpen ? 'secondary' : 'outline'} className="ml-auto" onClick={() => setPanelOpen((o) => !o)} title="Afficher ou masquer le panneau des sources">
          {panelOpen ? <PanelRightClose className="size-3.5" /> : <PanelRightOpen className="size-3.5" />} Sources{lastSourced >= 0 ? ` (${panelCitations.length})` : ''}
        </Button>
        <Button type="button" size="sm" variant="outline" disabled={msgs.length === 0} onClick={exportMarkdown} title="Exporter la conversation en Markdown (sans les extraits de code)">
          <Download className="size-3.5" /> Exporter
        </Button>
        {inTeam && !reader && (
          <Button type="button" size="sm" variant={current?.shared ? 'secondary' : 'outline'} disabled={busy || !currentId} onClick={() => void toggleShare()} title={current?.shared ? 'Partagée en lecture avec l’équipe : cliquer pour arrêter' : 'Partager cette conversation en lecture avec l’équipe'}>
            <Share2 className="size-3.5" /> {current?.shared ? 'Partagée' : 'Partager'}
          </Button>
        )}
        <Button type="button" size="sm" variant="outline" disabled={busy || !currentId} onClick={() => void deleteCurrent()} title="Supprimer cette conversation de l’historique">
          <Trash2 className="size-3.5" />
        </Button>
      </div>
      {reader && <KbSharedReader ownerName={reader.owner} busy={busy} onFork={() => void forkShared()} onClose={startNew} />}
      <div className="flex-1 overflow-y-auto p-4">
        {msgs.length === 0 && (
          <p className="mx-auto mt-10 max-w-md text-center text-sm text-muted-foreground">
            Posez une question sur le code ou la documentation indexés pour <b>{agentName}</b>. Les réponses citent leurs sources avec des références [n].
          </p>
        )}
        <div className="mx-auto flex max-w-3xl flex-col gap-4">
          {msgs.map((m, i) => (
            <div key={i} className={cn('flex gap-3', m.role === 'user' && 'flex-row-reverse')}>
              <div className="mt-1 flex size-7 shrink-0 items-center justify-center rounded-full bg-muted">
                {m.role === 'user' ? <User className="size-4" /> : <Bot className="size-4" />}
              </div>
              <div className={cn('min-w-0 max-w-[85%] rounded-xl px-3.5 py-2 text-sm', m.role === 'user' ? 'bg-primary text-primary-foreground' : 'bg-card ring-1 ring-foreground/10')}>
                {m.role === 'user' ? (
                  <>
                    <p className="whitespace-pre-wrap">{m.content}</p>
                    {!busy && !reader && (
                      <button type="button" className="mt-1 inline-flex items-center gap-1 text-[11px] opacity-70 hover:opacity-100" onClick={() => editQuestion(i)} title="Modifier cette question et la renvoyer (la suite de la conversation est retirée)">
                        <Pencil className="size-3" /> Modifier
                      </button>
                    )}
                  </>
                ) : (
                  <>
                    {m.content ? <Markdown
                        text={m.content}
                        onCite={(n) => {
                          setFocus({ msg: i, n })
                          setPanelOpen(true)
                        }}
                        preview={(n) => {
                          const c = m.citations?.find((x) => x.index === n)
                          return c ? `${c.path}:${c.start_line}-${c.end_line}\n\n${c.snippet.slice(0, 400)}${c.snippet.length > 400 ? '…' : ''}` : undefined
                        }}
                      /> : !m.error && <span className="text-muted-foreground">…</span>}
                    {m.error && <p className="text-destructive">{m.error}</p>}
                    {!busy && m.content && (
                      <div className="mt-2 flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
                        <button type="button" className="inline-flex items-center gap-1 hover:text-foreground" onClick={() => void copyAnswer(i)} title="Copier la réponse">
                          {copied === i ? <Check className="size-3" /> : <Copy className="size-3" />} {copied === i ? 'Copié' : 'Copier'}
                        </button>
                        {!reader && (
                          <>
                            <button type="button" className={cn('inline-flex items-center gap-1 hover:text-foreground', m.feedback === 'up' && 'text-primary')} aria-pressed={m.feedback === 'up'} onClick={() => rate(i, 'up')} title="Réponse utile">
                              <ThumbsUp className="size-3" />
                            </button>
                            <button type="button" className={cn('inline-flex items-center gap-1 hover:text-foreground', m.feedback === 'down' && 'text-destructive')} aria-pressed={m.feedback === 'down'} onClick={() => rate(i, 'down')} title="Réponse à côté">
                              <ThumbsDown className="size-3" />
                            </button>
                          </>
                        )}
                        {i === msgs.length - 1 && !reader && m.citations !== undefined && (
                          <>
                            <button type="button" className="inline-flex items-center gap-1 hover:text-foreground" onClick={() => regenerate(false)} title="Repose la même question">
                              <RefreshCw className="size-3" /> Régénérer
                            </button>
                            <button type="button" className="text-primary hover:underline" onClick={() => regenerate(true)} title="Repose la même question avec 25 extraits au lieu de 10">
                              Régénérer avec plus de contexte
                            </button>
                          </>
                        )}
                      </div>
                    )}
                    {m.rewritten && (
                      <p className="mt-2 text-xs text-muted-foreground" title="Votre question de suivi a été reformulée pour la recherche">
                        Recherche : « {m.rewritten} »
                      </p>
                    )}
                    {m.citations && m.citations.length > 0 && (
                      <details className="mt-2 text-xs" open={focus?.msg === i}>
                        <summary className="cursor-pointer text-muted-foreground">Sources ({m.citations.length})</summary>
                        <ul className="mt-1 flex flex-col gap-1.5">
                          {m.citations.map((c) => (
                            <li key={c.index} className={cn('rounded border p-1.5', focus?.msg === i && focus.n === c.index && 'border-primary bg-primary/10')}>
                              <div className="flex flex-wrap items-center gap-1.5 font-mono text-[11px]">
                                <span className="shrink-0">[{c.index}]</span>
                                {c.path.startsWith('confluence:') ? (
                                  <span className="min-w-0 truncate">{c.path}</span>
                                ) : (
                                  <button type="button" className="min-w-0 truncate text-left text-primary underline-offset-2 hover:underline" title="Ouvrir le fichier avec l’application par défaut" onClick={() => void openSource(c, false)}>
                                    {c.path}:{c.start_line}-{c.end_line}
                                  </button>
                                )}
                                {!c.path.startsWith('confluence:') && (
                                  <button type="button" className="ml-auto shrink-0 rounded px-1 font-sans text-muted-foreground hover:bg-accent hover:text-foreground" title="Afficher dans le dossier" onClick={() => void openSource(c, true)}>
                                    Afficher dans le dossier
                                  </button>
                                )}
                              </div>
                              <pre className={cn('mt-1 overflow-auto whitespace-pre-wrap text-[11px] text-muted-foreground', expanded.has(`${i}:${c.index}`) ? 'max-h-96' : 'line-clamp-3')}>{c.snippet}</pre>
                              {c.snippet.split('\n').length > 3 || c.snippet.length > 240 ? (
                                <button type="button" className="mt-0.5 text-[11px] text-primary hover:underline" onClick={() => toggleExpanded(`${i}:${c.index}`)}>
                                  {expanded.has(`${i}:${c.index}`) ? 'Réduire' : 'Voir tout l’extrait'}
                                </button>
                              ) : null}
                            </li>
                          ))}
                        </ul>
                      </details>
                    )}
                  </>
                )}
              </div>
            </div>
          ))}
          <div ref={bottom} />
        </div>
      </div>
      <div className="border-t p-3">
        {openError && <p className="mx-auto mb-2 max-w-3xl text-xs text-destructive">{openError}</p>}
        {notice && <p className="mx-auto mb-2 max-w-3xl text-xs text-destructive" role="alert">{notice}</p>}
        {!reader && (
          <div className="mx-auto mb-2 flex max-w-3xl flex-wrap items-center gap-2 text-xs">
            {kbs.length > 1 && (
              <Button type="button" size="sm" variant={activeKbs.length > 0 ? 'secondary' : 'outline'} onClick={() => setKbPickerOpen((o) => !o)} title="Choisir les bases de connaissance interrogées">
                {activeKbs.length > 0 ? `${activeKbs.length} base${activeKbs.length > 1 ? 's' : ''} sur ${kbs.length}` : 'Toutes les bases'}
              </Button>
            )}
            <label className="inline-flex cursor-pointer items-center gap-1.5 text-muted-foreground" title="Le modèle relit les extraits trouvés, écarte ceux qui n'aident pas et trie les autres : plus précis, un peu plus lent">
              <input type="checkbox" checked={rerank} onChange={(e) => { setRerank(e.target.checked); remember(`chat_rerank:${agentId}`, e.target.checked) }} />
              Précision renforcée
            </label>
          </div>
        )}
        {!reader && kbPickerOpen && kbs.length > 1 && (
          <div className="mx-auto mb-2 max-w-3xl rounded-md border bg-card p-2 text-xs">
            <ul>
              {kbs.map((k) => (
                <li key={k.id}>
                  <label className="flex cursor-pointer items-center gap-2 rounded px-1 py-0.5 hover:bg-accent">
                    <input type="checkbox" checked={activeKbs.length === 0 || activeKbs.includes(k.id)} onChange={() => {
                      const base = activeKbs.length === 0 ? kbs.map((x) => x.id) : activeKbs
                      const next = base.includes(k.id) ? base.filter((x) => x !== k.id) : [...base, k.id]
                      chooseKbs(next.length === kbs.length ? [] : next)
                    }} />
                    <span className="truncate">{k.name}</span>
                  </label>
                </li>
              ))}
            </ul>
            {activeKbs.length > 0 && <button type="button" className="mt-1 text-muted-foreground hover:underline" onClick={() => chooseKbs([])}>Toutes les bases</button>}
          </div>
        )}
        {!reader && files.length > 0 && (
          <div className="mx-auto mb-2 max-w-3xl text-xs">
            <div className="flex flex-wrap items-center gap-1.5">
              <Button type="button" size="sm" variant={selected.length > 0 ? 'secondary' : 'outline'} onClick={() => setPickerOpen((o) => !o)} title="Limiter la recherche à certains fichiers indexés">
                <Filter className="size-3.5" /> {selected.length > 0 ? `${selected.length} fichier${selected.length > 1 ? 's' : ''}` : 'Tous les fichiers'}
              </Button>
              {selected.map((f) => (
                <span key={f} className="inline-flex max-w-xs items-center gap-1 rounded bg-primary/15 px-1.5 py-0.5 font-mono text-[11px]">
                  <span className="truncate">{f}</span>
                  <button type="button" aria-label={`Retirer ${f}`} onClick={() => setSelected((s) => s.filter((x) => x !== f))}>
                    <X className="size-3" />
                  </button>
                </span>
              ))}
              {selected.length > 0 && (
                <button type="button" className="text-muted-foreground hover:underline" onClick={() => setSelected([])}>
                  Tout effacer
                </button>
              )}
            </div>
            {pickerOpen && (
              <div className="mt-1.5 rounded-md border bg-card p-2">
                <Input placeholder="Filtrer la liste…" value={fileQuery} onChange={(e) => setFileQuery(e.target.value)} />
                <ul className="mt-1.5 max-h-48 overflow-y-auto">
                  {files
                    .filter((f) => f.toLowerCase().includes(fileQuery.trim().toLowerCase()))
                    .slice(0, 200)
                    .map((f) => (
                      <li key={f}>
                        <label className="flex cursor-pointer items-center gap-2 rounded px-1 py-0.5 font-mono text-[11px] hover:bg-accent">
                          <input type="checkbox" checked={selected.includes(f)} onChange={() => setSelected((s) => (s.includes(f) ? s.filter((x) => x !== f) : [...s, f]))} />
                          <span className="truncate">{f}</span>
                        </label>
                      </li>
                    ))}
                </ul>
                {files.length > 200 && <p className="mt-1 text-muted-foreground">Seuls les 200 premiers fichiers sont listés : affinez avec le filtre.</p>}
              </div>
            )}
          </div>
        )}
        {!reader && <div className="mx-auto flex max-w-3xl items-end gap-2">
          <Textarea
            rows={2}
            value={input}
            placeholder="Votre question… (Entrée pour envoyer, Maj+Entrée pour un saut de ligne)"
            onChange={(e) => setInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && !e.shiftKey) {
                e.preventDefault()
                send()
              }
            }}
          />
          {busy ? (
            <Button type="button" variant="outline" onClick={stop} title="Arrêter la réponse (le texte déjà reçu est conservé)">
              <Square className="size-4" /> Arrêter
            </Button>
          ) : (
            <Button disabled={!input.trim()} onClick={send}>
              <Send className="size-4" />
            </Button>
          )}
        </div>}
      </div>
    </div>
    {panelOpen && (
      <aside className="flex w-96 max-w-[45%] shrink-0 flex-col border-l bg-card/40" aria-label="Sources de la réponse">
        <div className="flex items-center gap-2 border-b px-3 py-2 text-xs font-medium">
          <FileText className="size-3.5" />
          {panelCitations.length === 0
            ? 'Sources'
            : `${panelCitations.length} extrait${panelCitations.length > 1 ? 's' : ''} dans ${new Set(panelCitations.map((c) => c.path)).size} fichier${new Set(panelCitations.map((c) => c.path)).size > 1 ? 's' : ''}`}
          <button type="button" className="ml-auto rounded p-0.5 text-muted-foreground hover:bg-accent" aria-label="Fermer le panneau" onClick={() => setPanelOpen(false)}>
            <X className="size-3.5" />
          </button>
        </div>
        <div className="flex-1 overflow-y-auto p-2">
          {panelCitations.length === 0 ? (
            <p className="p-2 text-xs text-muted-foreground">Les extraits qui appuient une réponse s’affichent ici. Cliquez un numéro [n] dans la réponse pour le retrouver.</p>
          ) : (
            <ul className="flex flex-col gap-2">
              {panelCitations.map((c) => {
                const active = focus?.msg === panelMsg && focus.n === c.index
                return (
                  <li key={c.index} ref={(el) => { if (active && el) el.scrollIntoView({ block: 'nearest' }) }} className={cn('rounded border p-2 text-xs', active && 'border-primary bg-primary/10')}>
                    <div className="flex items-center gap-1.5 font-mono text-[11px]">
                      <span className="shrink-0 font-semibold">[{c.index}]</span>
                      <span className="min-w-0 truncate" title={c.path}>{c.path}</span>
                    </div>
                    <div className="text-[10px] text-muted-foreground">lignes {c.start_line}–{c.end_line}</div>
                    <pre className="mt-1 max-h-56 overflow-auto whitespace-pre-wrap text-[11px] text-muted-foreground">{c.snippet}</pre>
                    {!c.path.startsWith('confluence:') && (
                      <div className="mt-1 flex gap-3">
                        <button type="button" className="text-primary hover:underline" onClick={() => void openSource(c, false)}>
                          Ouvrir
                        </button>
                        <button type="button" className="text-muted-foreground hover:underline" onClick={() => void openSource(c, true)}>
                          Afficher dans le dossier
                        </button>
                      </div>
                    )}
                  </li>
                )
              })}
            </ul>
          )}
        </div>
      </aside>
    )}
    </div>
  )
}
