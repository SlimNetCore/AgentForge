import { markdown } from '@codemirror/lang-markdown'
import { forceLinting } from '@codemirror/lint'
import CodeMirror, { EditorView, type ReactCodeMirrorRef } from '@uiw/react-codemirror'
import { AlertTriangle, Bold, CheckCircle2, Code, Copy, Download, Heading2, Info, List, ListOrdered, Save, Trash2, Upload, Wand2, XCircle } from 'lucide-react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'

import { Markdown } from '@/components/chat/Markdown'
import { ConfirmDelete } from '@/components/ConfirmDelete'
import { VersionHistory } from '@/components/VersionHistory'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import { Textarea } from '@/components/ui/textarea'
import { api, errorMessage } from '@/lib/api'
import { SKILL_STARTERS, parseSkill, serializeSkill, slugify, type SkillDoc } from '@/lib/skill'
import { skillAssist, type AssistSource } from '@/lib/skillAssist'
import { applyFixes, compileSkill, type Fix, type Problem } from '@/lib/skillLint'
import type { Agent, Skill } from '@/lib/types'
import { timeAgo } from '@/lib/ui'
import { cn } from '@/lib/utils'
import { usePrefs } from '@/stores/prefs'

const NL = String.fromCharCode(10)
const SETUP = { foldGutter: false, highlightActiveLine: true, autocompletion: false }

const SECTIONS: { label: string; text: string }[] = [
  { label: 'Quand l’utiliser', text: ['# Quand l’utiliser', '- …', ''].join(NL) },
  { label: 'Étapes', text: ['# Étapes', '1. …', '2. …', ''].join(NL) },
  { label: 'Contraintes', text: ['# Contraintes', '- …', ''].join(NL) },
  { label: 'Format de la réponse', text: ['# Format de la réponse', '…', ''].join(NL) },
  { label: 'Exemple', text: ['# Exemple', '**Demande :** …', '', '**Réponse attendue :** …', ''].join(NL) },
  { label: 'Critères de fin', text: ['# Critères de fin', '- …', ''].join(NL) },
]

interface Props {
  /** Skill existant, ou `null` pour une création. */
  skill: Skill | null
  skills: Skill[]
  agents: Agent[]
  onSaved: (id: string) => void
  onDeleted: () => void
}

/** Éditeur de skill : formulaire ou source, compilation en direct (erreurs et bonnes pratiques soulignées, corrections), aide à la saisie, aperçu, agents utilisateurs. */
export function SkillEditor({ skill, skills, agents, onSaved, onDeleted }: Props) {
  const [content, setContent] = useState(skill?.content ?? SKILL_STARTERS[0].content)
  const [mode, setMode] = useState<'form' | 'source'>('form')
  const [catalog, setCatalog] = useState<{ name: string; description: string }[]>([])
  const [users, setUsers] = useState<Set<string>>(new Set())
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const editor = useRef<ReactCodeMirrorRef>(null)
  const sourceEditor = useRef<ReactCodeMirrorRef>(null)
  /** Problème à montrer une fois l'éditeur de la source affiché. */
  const [pending, setPending] = useState<Problem | null>(null)
  const theme = usePrefs((s) => s.theme)
  const fileInput = useRef<HTMLInputElement>(null)

  useEffect(() => {
    void api.toolCatalog().then(setCatalog).catch(() => setCatalog([]))
  }, [])
  // Agents qui utilisent déjà ce skill.
  useEffect(() => {
    if (!skill) return setUsers(new Set())
    let cancelled = false
    void Promise.all(agents.map((a) => api.skillListForAgent(a.id).then((list) => (list.some((s) => s.id === skill.id) ? a.id : null)))).then((ids) => {
      if (!cancelled) setUsers(new Set(ids.filter((x): x is string => x !== null)))
    })
    return () => {
      cancelled = true
    }
  }, [skill, agents])

  const doc = useMemo(() => parseSkill(content), [content])
  const problems = useMemo(
    () => compileSkill(content, { tools: catalog.map((t) => t.name), otherNames: skills.filter((s) => s.id !== skill?.id).map((s) => s.name) }),
    [content, catalog, skills, skill],
  )
  const errors = problems.filter((p) => p.severity === 'error').length
  const warnings = problems.filter((p) => p.severity === 'warning').length
  const fixes = problems.map((p) => p.fix).filter((f): f is Fix => f !== undefined)
  const blocking = errors > 0
  // Les instructions sont la fin du fichier : leur position sert à situer les problèmes dans l'éditeur du formulaire.
  const bodyStart = doc ? content.length - doc.body.length : 0

  const applyFix = useCallback((p: Problem) => {
    const fix = p.fix
    if (fix) setContent((c) => applyFixes(c, [fix]))
  }, [])
  // Les éditeurs relisent cet état à chaque passe d'analyse, sans être recréés à chaque frappe.
  const assist = useRef<{ source: AssistSource; body: AssistSource }>({ source: { problems: [], offset: 0, tools: [], fix: applyFix }, body: { problems: [], offset: 0, tools: [], fix: applyFix } })
  useEffect(() => {
    assist.current = { source: { problems, offset: 0, tools: catalog, fix: applyFix }, body: { problems, offset: bodyStart, tools: catalog, fix: applyFix } }
    for (const ref of [editor, sourceEditor]) if (ref.current?.view) forceLinting(ref.current.view)
  }, [problems, bodyStart, catalog, applyFix, mode])
  const sourceExtensions = useMemo(() => [markdown(), EditorView.lineWrapping, ...skillAssist(() => assist.current.source)], [])
  const bodyExtensions = useMemo(() => [markdown(), EditorView.lineWrapping, ...skillAssist(() => assist.current.body)], [])

  const select = (view: EditorView | undefined, from: number, to: number) => {
    if (!view) return
    const max = view.state.doc.length
    const anchor = Math.min(Math.max(from, 0), max)
    view.dispatch({ selection: { anchor, head: Math.min(Math.max(to, anchor), max) }, effects: EditorView.scrollIntoView(anchor, { y: 'center' }) })
    view.focus()
  }
  /** Montre un problème dans l'éditeur ; ceux du frontmatter ouvrent la source. */
  const reveal = (p: Problem) => {
    if (mode === 'form' && doc && p.from >= bodyStart) select(editor.current?.view, p.from - bodyStart, p.to - bodyStart)
    else if (mode === 'source' || !doc) select(sourceEditor.current?.view, p.from, p.to)
    else {
      setMode('source')
      setPending(p)
    }
  }
  useEffect(() => {
    if (!pending || mode !== 'source') return
    // L'éditeur de la source vient d'être monté : sa vue n'existe qu'au rendu suivant.
    const timer = setTimeout(() => {
      select(sourceEditor.current?.view, pending.from, pending.to)
      setPending(null)
    }, 80)
    return () => clearTimeout(timer)
  }, [pending, mode])
  const dirty = skill ? content !== skill.content : true
  const tokens = Math.round(content.length / 4)

  const patch = (p: Partial<SkillDoc>) => doc && setContent(serializeSkill({ ...doc, ...p }))

  /** Insère du texte à la position du curseur dans les instructions (ou à la fin si l'éditeur n'a pas le focus). */
  const insert = (text: string, wrap?: [string, string]) => {
    const view = editor.current?.view
    if (!view) return patch({ body: `${doc?.body ?? ''}${NL}${text}` })
    const sel = view.state.selection.main
    const selected = view.state.sliceDoc(sel.from, sel.to)
    const replacement = wrap ? `${wrap[0]}${selected || 'texte'}${wrap[1]}` : text
    view.dispatch({ changes: { from: sel.from, to: sel.to, insert: replacement }, selection: { anchor: sel.from + replacement.length } })
    view.focus()
  }

  const run = async (fn: () => Promise<void>) => {
    setBusy(true)
    setError(null)
    try {
      await fn()
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setBusy(false)
    }
  }

  const save = () =>
    run(async () => {
      if (!doc) throw 'Frontmatter invalide.'
      if (skill) {
        await api.skillUpdate(skill.id, content)
        onSaved(skill.id)
      } else {
        const created = await api.skillCreate({ id: crypto.randomUUID(), name: doc.name, description: doc.description, content, origin: 'static', status: 'approved', agent_id: null, created_at: new Date().toISOString() })
        onSaved(created.id)
      }
    })

  const duplicate = () =>
    run(async () => {
      if (!doc) return
      const copy = serializeSkill({ ...doc, name: `${doc.name}-copie` })
      const created = await api.skillCreate({ id: crypto.randomUUID(), name: `${doc.name}-copie`, description: doc.description, content: copy, origin: 'static', status: 'approved', agent_id: null, created_at: new Date().toISOString() })
      onSaved(created.id)
    })

  const exportFile = () => {
    const url = URL.createObjectURL(new Blob([content], { type: 'text/markdown' }))
    const a = document.createElement('a')
    a.href = url
    a.download = 'SKILL.md'
    a.click()
    URL.revokeObjectURL(url)
  }

  const toggleUser = (agentId: string) =>
    run(async () => {
      if (!skill) return
      const on = users.has(agentId)
      await (on ? api.skillUnassign(agentId, skill.id) : api.skillAssign(agentId, skill.id))
      setUsers((prev) => {
        const next = new Set(prev)
        if (on) next.delete(agentId)
        else next.add(agentId)
        return next
      })
    })

  const toolbar = (
    <div className="flex flex-wrap items-center gap-1 border-b bg-muted/30 px-2 py-1">
      <Button type="button" size="icon-xs" variant="ghost" title="Titre" onClick={() => insert(`${NL}## Titre${NL}`)}>
        <Heading2 />
      </Button>
      <Button type="button" size="icon-xs" variant="ghost" title="Gras" onClick={() => insert('', ['**', '**'])}>
        <Bold />
      </Button>
      <Button type="button" size="icon-xs" variant="ghost" title="Code" onClick={() => insert('', ['`', '`'])}>
        <Code />
      </Button>
      <Button type="button" size="icon-xs" variant="ghost" title="Liste" onClick={() => insert(`${NL}- …${NL}- …${NL}`)}>
        <List />
      </Button>
      <Button type="button" size="icon-xs" variant="ghost" title="Étapes numérotées" onClick={() => insert(`${NL}1. …${NL}2. …${NL}`)}>
        <ListOrdered />
      </Button>
      <span className="mx-1 h-4 w-px bg-border" />
      <span className="text-[11px] text-muted-foreground">Insérer une section :</span>
      {SECTIONS.map((s) => (
        <button key={s.label} type="button" className="rounded px-1.5 py-0.5 text-[11px] text-muted-foreground hover:bg-accent hover:text-foreground" onClick={() => insert(`${NL}${s.text}`)}>
          {s.label}
        </button>
      ))}
    </div>
  )

  const key = 'rounded border px-1 font-mono'
  const assistHint = (
    <p className="text-[11px] leading-5 text-muted-foreground" data-testid="assist-hint">
      Aide à la saisie : <kbd className={key}>#</kbd> propose les sections, <kbd className={key}>/</kbd> en début de ligne insère un modèle, <kbd className={key}>{'`'}</kbd> propose les outils, <kbd className={key}>Ctrl</kbd>+
      <kbd className={key}>Espace</kbd> ouvre les suggestions, <kbd className={key}>Tab</kbd> passe au champ suivant. Survolez un passage souligné pour voir le problème et sa correction.
    </p>
  )

  return (
    <div className="flex h-full min-h-0 flex-col">
      {/* Barre d'actions */}
      <div className="flex flex-wrap items-center gap-2 border-b p-3">
        <span className="text-sm font-medium">{skill ? skill.name : 'Nouveau skill'}</span>
        {skill && <Badge variant="outline">{skill.origin === 'learned' ? 'appris par un agent' : 'écrit à la main'}</Badge>}
        {skill && <span className="text-xs text-muted-foreground">{timeAgo(skill.created_at)}</span>}
        {skill && dirty && <span className="text-xs text-state-waiting">modifications non enregistrées</span>}
        <span className="text-xs text-muted-foreground">≈ {tokens} jetons</span>
        <div className="ml-auto flex flex-wrap items-center gap-2">
          <div className="flex overflow-hidden rounded-md border text-xs">
            {(['form', 'source'] as const).map((m) => (
              <button key={m} type="button" onClick={() => setMode(m)} className={cn('px-2 py-1', mode === m ? 'bg-accent font-medium' : 'text-muted-foreground hover:bg-accent/50')}>
                {m === 'form' ? 'Formulaire' : 'Source SKILL.md'}
              </button>
            ))}
          </div>
          <input
            ref={fileInput}
            type="file"
            accept=".md,text/markdown,text/plain"
            className="hidden"
            onChange={(e) => {
              const f = e.target.files?.[0]
              if (f) void f.text().then(setContent)
              e.target.value = ''
            }}
          />
          <Button size="sm" variant="outline" title="Charger un fichier SKILL.md" onClick={() => fileInput.current?.click()}>
            <Upload className="size-3.5" /> Importer
          </Button>
          <Button size="sm" variant="outline" onClick={exportFile}>
            <Download className="size-3.5" /> Exporter
          </Button>
          {skill && (
            <Button size="sm" variant="outline" disabled={busy} onClick={() => void duplicate()}>
              <Copy className="size-3.5" /> Dupliquer
            </Button>
          )}
          {skill && <VersionHistory entityType="skill" entityId={skill.id} currentText={skill.content} toText={(c) => c} onRestored={() => onSaved(skill.id)} />}
          <Button size="sm" disabled={busy || blocking || !dirty} onClick={() => void save()}>
            <Save className="size-3.5" /> {skill ? 'Enregistrer' : 'Créer le skill'}
          </Button>
          {skill && (
            <ConfirmDelete
              title={`Supprimer le skill « ${skill.name} » ?`}
              description={`Il est retiré des ${users.size} agent(s) qui l’utilisent. Son historique de versions disparaît aussi. Cette action est définitive.`}
              onConfirm={async () => {
                await api.skillDelete(skill.id)
                onDeleted()
              }}
              variant="destructive"
              size="sm"
              trigger={<Trash2 className="size-3.5" />}
              triggerTitle="Supprimer ce skill"
            />
          )}
        </div>
      </div>
      {error && <p className="border-b bg-destructive/10 px-3 py-1.5 text-sm text-destructive">{error}</p>}

      <div className="min-h-0 flex-1 overflow-y-auto lg:grid lg:grid-cols-[minmax(0,1fr)_minmax(0,26rem)] lg:overflow-hidden">
        {/* Édition */}
        <div className="flex flex-col gap-3 p-3 lg:min-h-0 lg:overflow-y-auto">
          {!skill && (
            <div className="flex flex-wrap items-center gap-2 text-sm">
              <span className="text-muted-foreground">Partir d’un modèle :</span>
              {SKILL_STARTERS.map((s) => (
                <Button key={s.id} size="xs" variant="outline" onClick={() => setContent(s.content)}>
                  {s.label}
                </Button>
              ))}
            </div>
          )}

          {mode === 'source' || !doc ? (
            <>
              {!doc && <p className="text-sm text-state-waiting">Le frontmatter est illisible : corrigez la source pour retrouver le formulaire.</p>}
              <div className="min-h-0 flex-1 overflow-hidden rounded-md border">
                <CodeMirror ref={sourceEditor} value={content} theme={theme} height="62vh" extensions={sourceExtensions} basicSetup={SETUP} onChange={setContent} />
              </div>
              {assistHint}
            </>
          ) : (
            <>
              <div className="grid gap-3 sm:grid-cols-2">
                <div className="grid gap-1.5">
                  <Label htmlFor="sk-name">Nom</Label>
                  <div className="flex gap-1.5">
                    <Input id="sk-name" value={doc.name} onChange={(e) => patch({ name: e.target.value })} />
                    {doc.name !== slugify(doc.name) && doc.name.trim() && (
                      <Button type="button" size="sm" variant="outline" title="Minuscules, chiffres et tirets" onClick={() => patch({ name: slugify(doc.name) })}>
                        Normaliser
                      </Button>
                    )}
                  </div>
                </div>
                <div className="grid gap-1.5">
                  <Label htmlFor="sk-desc">
                    Description <span className="font-normal text-muted-foreground">({doc.description.length} caractères)</span>
                  </Label>
                  <Textarea id="sk-desc" rows={2} value={doc.description} placeholder="Ce que fait le skill, et dans quel cas l’agent doit l’appliquer." onChange={(e) => patch({ description: e.target.value })} />
                </div>
              </div>

              <div className="grid gap-1.5">
                <Label>Outils autorisés</Label>
                <label className="flex items-center gap-2 text-sm">
                  <Switch checked={doc.tools.length === 0} onCheckedChange={(none) => patch({ tools: none ? [] : ['fs_read'] })} />
                  Aucune restriction (l’agent garde tous ses outils)
                </label>
                {doc.tools.length > 0 && (
                  <div className="flex flex-wrap gap-1.5">
                    {[...new Set([...catalog.map((t) => t.name), ...doc.tools])].map((name) => {
                      const on = doc.tools.includes(name)
                      const known = catalog.some((t) => t.name === name)
                      return (
                        <button
                          key={name}
                          type="button"
                          title={catalog.find((t) => t.name === name)?.description ?? 'Outil inconnu dans cette installation'}
                          onClick={() => patch({ tools: on ? doc.tools.filter((t) => t !== name) : [...doc.tools, name] })}
                          className={cn('rounded-md border px-2 py-0.5 font-mono text-xs', on ? 'border-primary bg-primary/15 text-foreground' : 'text-muted-foreground hover:bg-accent/50', !known && 'border-state-waiting/50')}
                        >
                          {name}
                        </button>
                      )
                    })}
                  </div>
                )}
                {doc.tools.length > 0 && <p className="text-xs text-muted-foreground">Un agent qui utilise ce skill est limité aux outils sélectionnés (union de tous ses skills).</p>}
              </div>

              <div className="flex min-h-0 flex-1 flex-col gap-1.5">
                <Label>Instructions</Label>
                <div className="overflow-hidden rounded-md border">
                  {toolbar}
                  <CodeMirror ref={editor} value={doc.body} theme={theme} height="44vh" extensions={bodyExtensions} basicSetup={SETUP} onChange={(body) => patch({ body })} />
                </div>
                {assistHint}
              </div>
            </>
          )}
        </div>

        {/* Aperçu, contrôles, agents */}
        <div className="flex flex-col gap-3 border-t p-3 lg:min-h-0 lg:overflow-y-auto lg:border-t-0 lg:border-l">
          <section data-testid="skill-problems">
            <div className="mb-1.5 flex items-center gap-2">
              <span className="text-xs font-medium tracking-wide text-muted-foreground uppercase">Compilation</span>
              <span className={cn('text-xs', errors > 0 ? 'text-state-error' : warnings > 0 ? 'text-state-waiting' : 'text-state-success')}>
                {errors > 0 ? `${errors} erreur${errors > 1 ? 's' : ''}` : 'aucune erreur'}
                {warnings > 0 && ` · ${warnings} avertissement${warnings > 1 ? 's' : ''}`}
              </span>
              {fixes.length > 1 && (
                <Button size="xs" variant="outline" className="ml-auto" onClick={() => setContent((c) => applyFixes(c, fixes))}>
                  <Wand2 className="size-3" /> Tout corriger ({fixes.length})
                </Button>
              )}
            </div>
            {errors > 0 && <p className="mb-1.5 text-xs text-state-error">Le skill ne peut pas être enregistré tant qu’il reste une erreur.</p>}
            {problems.length === 0 ? (
              <p className="flex items-center gap-1.5 text-xs">
                <CheckCircle2 className="size-3.5 text-state-success" /> Le skill est valide et suit les bonnes pratiques.
              </p>
            ) : (
              <ul className="grid gap-0.5">
                {problems.map((p, i) => {
                  const Icon = p.severity === 'error' ? XCircle : p.severity === 'warning' ? AlertTriangle : Info
                  return (
                    <li key={`${p.rule}-${p.from}-${i}`} className="flex items-start gap-1.5 text-xs">
                      <button type="button" onClick={() => reveal(p)} title="Aller à ce passage" className="flex min-w-0 flex-1 items-start gap-1.5 rounded px-1 py-0.5 text-left hover:bg-accent/60">
                        <Icon className={cn('mt-0.5 size-3.5 shrink-0', p.severity === 'error' ? 'text-state-error' : p.severity === 'warning' ? 'text-state-waiting' : 'text-sky-400')} />
                        <span className="shrink-0 font-mono text-[11px] text-muted-foreground">L{p.line}</span>
                        <span>{p.message}</span>
                      </button>
                      {p.fix && (
                        <Button size="xs" variant="outline" className="shrink-0" title={p.fix.label} onClick={() => applyFix(p)}>
                          <Wand2 className="size-3" /> Corriger
                        </Button>
                      )}
                    </li>
                  )
                })}
              </ul>
            )}
          </section>

          {skill && (
            <section>
              <div className="mb-1.5 text-xs font-medium tracking-wide text-muted-foreground uppercase">Agents qui l’utilisent ({users.size})</div>
              {skill.status !== 'approved' ? (
                <p className="text-xs text-muted-foreground">Ce skill doit être approuvé avant d’être attribué.</p>
              ) : (
                <div className="flex flex-wrap gap-1.5">
                  {agents.map((a) => (
                    <button
                      key={a.id}
                      type="button"
                      disabled={busy || skill.agent_id === a.id}
                      title={skill.agent_id === a.id ? 'Appris par cet agent' : a.role}
                      onClick={() => void toggleUser(a.id)}
                      className={cn('rounded-md border px-2 py-0.5 text-xs', users.has(a.id) ? 'border-primary bg-primary/15' : 'text-muted-foreground hover:bg-accent/50')}
                    >
                      {a.name}
                    </button>
                  ))}
                  {agents.length === 0 && <span className="text-xs text-muted-foreground">Aucun agent.</span>}
                </div>
              )}
            </section>
          )}

          <section className="min-h-0">
            <div className="mb-1.5 text-xs font-medium tracking-wide text-muted-foreground uppercase">Aperçu — ce que lit l’agent</div>
            <div className="rounded-lg border bg-muted/20 p-3">
              {doc ? (
                <>
                  <div className="text-base font-semibold">{doc.name || 'sans nom'}</div>
                  <p className="mt-0.5 text-sm text-muted-foreground">{doc.description || 'Sans description.'}</p>
                  {doc.tools.length > 0 && (
                    <div className="mt-2 flex flex-wrap gap-1">
                      {doc.tools.map((t) => (
                        <code key={t} className="rounded bg-muted px-1.5 py-0.5 text-[11px]">
                          {t}
                        </code>
                      ))}
                    </div>
                  )}
                  <div className="mt-2 border-t pt-2">
                    <Markdown text={doc.body} plain />
                  </div>
                </>
              ) : (
                <pre className="text-xs whitespace-pre-wrap">{content}</pre>
              )}
            </div>
          </section>
        </div>
      </div>
    </div>
  )
}
