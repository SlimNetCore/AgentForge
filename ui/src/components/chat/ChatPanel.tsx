import { Bot, FileText, Filter, PanelRightClose, PanelRightOpen, Plus, Send, Trash2, User, X } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'

import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Textarea } from '@/components/ui/textarea'
import { api, errorMessage } from '@/lib/api'
import type { Citation } from '@/lib/types'
import { cn } from '@/lib/utils'

import { Markdown } from './Markdown'

interface Msg {
  role: 'user' | 'assistant'
  content: string
  citations?: Citation[]
  /** Question réécrite en question autonome pour la recherche. */
  rewritten?: string
  error?: string
}

interface Conversation {
  id: string
  title: string
  updated: number
  msgs: Msg[]
}

const MAX_CONVERSATIONS = 30

export function ChatPanel({ agentId, agentName }: { agentId: string; agentName: string }) {
  const [msgs, setMsgs] = useState<Msg[]>([])
  const [input, setInput] = useState('')
  const [busy, setBusy] = useState(false)
  const [focus, setFocus] = useState<{ msg: number; n: number } | null>(null)
  const bottom = useRef<HTMLDivElement>(null)

  const [files, setFiles] = useState<string[]>([])
  const [selected, setSelected] = useState<string[]>([])
  const [pickerOpen, setPickerOpen] = useState(false)
  const [fileQuery, setFileQuery] = useState('')
  // Historique : conversations enregistrées par agent (réglage `chat_history:<agent>`), la plus récente en premier.
  const historyKey = `chat_history:${agentId}`
  const [convs, setConvs] = useState<Conversation[]>([])
  const [currentId, setCurrentId] = useState<string | null>(null)
  const currentRef = useRef<string | null>(null)
  const msgsRef = useRef<Msg[]>([])
  msgsRef.current = msgs
  useEffect(() => {
    let cancelled = false
    setConvs([])
    void api.settingsGet<{ items?: Conversation[] }>(historyKey).then((v) => !cancelled && setConvs(v?.items ?? [])).catch(() => undefined)
    return () => {
      cancelled = true
    }
  }, [historyKey])
  const startNew = () => {
    currentRef.current = null
    setCurrentId(null)
    setMsgs([])
    setFocus(null)
  }
  const openConversation = (id: string) => {
    const conv = convs.find((x) => x.id === id)
    if (!conv || busy) return
    currentRef.current = id
    setCurrentId(id)
    setMsgs(conv.msgs)
    setFocus(null)
  }
  const persist = (next: Conversation[]) => {
    setConvs(next)
    void api.settingsSet(historyKey, { items: next }).catch(() => undefined)
  }
  const saveCurrent = () => {
    const list = msgsRef.current.filter((m) => m.content || m.error)
    const firstQuestion = list.find((m) => m.role === 'user')
    if (!firstQuestion) return
    const id = currentRef.current ?? crypto.randomUUID()
    currentRef.current = id
    setCurrentId(id)
    const stored = list.map((m) => (m.citations ? { ...m, citations: m.citations.map((c) => ({ ...c, snippet: c.snippet.slice(0, 600) })) } : m))
    const conv: Conversation = { id, title: firstQuestion.content.slice(0, 70), updated: Date.now(), msgs: stored }
    persist([conv, ...convs.filter((x) => x.id !== id)].slice(0, MAX_CONVERSATIONS))
  }
  const deleteCurrent = () => {
    if (currentId) persist(convs.filter((x) => x.id !== currentId))
    startNew()
  }

  useEffect(() => {
    startNew()
    setSelected([])
    setPickerOpen(false)
    let cancelled = false
    void api.chatFiles(agentId).then((f) => !cancelled && setFiles(f)).catch(() => !cancelled && setFiles([]))
    return () => {
      cancelled = true
    }
  }, [agentId])
  useEffect(() => {
    bottom.current?.scrollIntoView({ block: 'end' })
  }, [msgs])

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
    if (!question || busy) return
    setInput('')
    void ask(question, msgs, false)
  }

  /** Repose la dernière question avec plus d'extraits (25 au lieu de 10), en remplaçant la réponse. */
  const regenerate = () => {
    if (busy || msgs.length < 2) return
    const question = msgs[msgs.length - 2]
    if (question.role !== 'user') return
    void ask(question.content, msgs.slice(0, -2), true)
  }

  const ask = async (question: string, before: Msg[], wide: boolean) => {
    const history = before.filter((m) => !m.error).map((m) => ({ role: m.role, content: m.content }))
    setBusy(true)
    setMsgs([...before, { role: 'user', content: question }, { role: 'assistant', content: '' }])
    try {
      await api.chatSend(agentId, history, question, (e) => {
        if (e.type === 'rewritten') patchLast((m) => ({ ...m, rewritten: e.query }))
        else if (e.type === 'sources') patchLast((m) => ({ ...m, citations: e.citations }))
        else if (e.type === 'delta') patchLast((m) => ({ ...m, content: m.content + e.text }))
        else if (e.type === 'error') patchLast((m) => ({ ...m, error: e.message }))
      }, selected, wide)
    } catch (e) {
      patchLast((m) => ({ ...m, error: errorMessage(e) }))
    } finally {
      setBusy(false)
      // L'état n'est à jour qu'après le rendu : on enregistre au tour suivant.
      setTimeout(saveCurrent, 0)
    }
  }

  return (
    <div className="flex h-full min-h-0">
    <div className="flex h-full min-h-0 min-w-0 flex-1 flex-col">
      <div className="flex items-center gap-2 border-b px-4 py-2 text-xs">
        <select
          className="h-8 min-w-0 max-w-sm flex-1 rounded-md border bg-background px-2"
          value={currentId ?? ''}
          disabled={busy}
          onChange={(e) => (e.target.value ? openConversation(e.target.value) : startNew())}
          aria-label="Conversations précédentes"
        >
          <option value="">{convs.length === 0 ? 'Nouvelle conversation' : `Nouvelle conversation (${convs.length} enregistrée${convs.length > 1 ? 's' : ''})`}</option>
          {convs.map((x) => (
            <option key={x.id} value={x.id}>
              {new Date(x.updated).toLocaleString('fr-FR', { day: '2-digit', month: '2-digit', hour: '2-digit', minute: '2-digit' })} — {x.title}
            </option>
          ))}
        </select>
        <Button type="button" size="sm" variant="outline" disabled={busy || msgs.length === 0} onClick={startNew}>
          <Plus className="size-3.5" /> Nouvelle
        </Button>
        <Button type="button" size="sm" variant={panelOpen ? 'secondary' : 'outline'} className="ml-auto" onClick={() => setPanelOpen((o) => !o)} title="Afficher ou masquer le panneau des sources">
          {panelOpen ? <PanelRightClose className="size-3.5" /> : <PanelRightOpen className="size-3.5" />} Sources{lastSourced >= 0 ? ` (${panelCitations.length})` : ''}
        </Button>
        <Button type="button" size="sm" variant="outline" disabled={busy || !currentId} onClick={deleteCurrent} title="Supprimer cette conversation de l’historique">
          <Trash2 className="size-3.5" />
        </Button>
      </div>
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
                  <p className="whitespace-pre-wrap">{m.content}</p>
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
                    {i === msgs.length - 1 && !busy && m.citations !== undefined && (
                      <button type="button" className="mt-2 text-xs text-primary hover:underline" onClick={regenerate} title="Repose la même question avec 25 extraits au lieu de 10">
                        Régénérer avec plus de contexte
                      </button>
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
        {files.length > 0 && (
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
        <div className="mx-auto flex max-w-3xl items-end gap-2">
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
          <Button disabled={busy || !input.trim()} onClick={send}>
            <Send className="size-4" />
          </Button>
        </div>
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
