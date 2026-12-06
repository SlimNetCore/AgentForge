import { AlertTriangle, Braces, Eye, FlaskConical, Play } from 'lucide-react'
import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react'

import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Label } from '@/components/ui/label'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { Textarea } from '@/components/ui/textarea'
import { TOOL_TOKENS, tokensOf } from '@/lib/advisor'
import { api, errorMessage, type PromptPreview } from '@/lib/api'
import { PROMPT_VARS, openVarAt, unknownVars, type PromptVar } from '@/lib/promptVars'
import type { Agent } from '@/lib/types'
import { cn } from '@/lib/utils'
import { useAppStore } from '@/stores/app'

import { RunCard, useRun } from './AgentBench'

const nf = (n: number) => n.toLocaleString('fr-FR')

/** Zone de saisie des instructions, avec complétion des variables dès que l'on tape « {{ ». */
function PromptField({ id, value, onChange, rows, vars, className }: { id?: string; value: string; onChange: (v: string) => void; rows: number; vars: PromptVar[]; className?: string }) {
  const box = useRef<HTMLTextAreaElement>(null)
  const [open, setOpen] = useState<{ start: number; query: string } | null>(null)
  const [index, setIndex] = useState(0)
  /** Position du curseur à rétablir après une insertion. */
  const caret = useRef<number | null>(null)

  const matches = useMemo(() => {
    if (!open) return []
    const q = open.query.toLowerCase()
    return vars.filter((v) => v.name.toLowerCase().startsWith(q) && v.name.toLowerCase() !== q).slice(0, 8)
  }, [open, vars])

  useEffect(() => {
    if (caret.current !== null && box.current) {
      box.current.setSelectionRange(caret.current, caret.current)
      caret.current = null
    }
  }, [value])

  const track = () => {
    const el = box.current
    if (!el) return
    const next = el.selectionStart === el.selectionEnd ? openVarAt(el.value, el.selectionStart) : null
    setOpen(next)
    setIndex(0)
  }

  const insert = (v: PromptVar) => {
    const el = box.current
    if (!el || !open) return
    const end = el.selectionStart
    // Une variable à compléter (« sortie. ») reste ouverte : l'utilisateur écrit la suite.
    const closing = value.slice(end).startsWith('}}') ? '' : '}}'
    const text = v.open ? `{{${v.name}` : `{{${v.name}${closing}`
    caret.current = open.start + text.length + (!v.open && closing === '' ? 2 : 0)
    onChange(value.slice(0, open.start) + text + value.slice(end))
    setOpen(v.open ? { start: open.start, query: v.name } : null)
    el.focus()
  }

  const key = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (!open || matches.length === 0) return
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      setIndex((i) => (i + (e.key === 'ArrowDown' ? 1 : matches.length - 1)) % matches.length)
    } else if (e.key === 'Enter' || e.key === 'Tab') {
      e.preventDefault()
      insert(matches[index])
    } else if (e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      setOpen(null)
    }
  }

  const listId = `${id ?? 'prompt'}-vars`
  return (
    <div className="relative">
      <Textarea
        id={id}
        ref={box}
        rows={rows}
        value={value}
        role="combobox"
        aria-expanded={matches.length > 0}
        aria-controls={listId}
        aria-autocomplete="list"
        aria-activedescendant={matches.length > 0 ? `${listId}-${index}` : undefined}
        spellCheck={false}
        className={cn('font-mono text-xs leading-5 md:text-xs', className)}
        onChange={(e) => {
          onChange(e.target.value)
          setOpen(e.target.selectionStart === e.target.selectionEnd ? openVarAt(e.target.value, e.target.selectionStart) : null)
          setIndex(0)
        }}
        onKeyDown={key}
        onKeyUp={(e) => {
          if (['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(e.key)) track()
        }}
        onClick={track}
        onBlur={() => window.setTimeout(() => setOpen(null), 150)}
      />
      {matches.length > 0 && (
        <ul id={listId} role="listbox" data-testid="prompt-vars" className="absolute top-full left-0 z-50 mt-1 max-h-64 w-full max-w-md overflow-y-auto rounded-lg bg-popover p-1 text-popover-foreground shadow-md ring-1 ring-foreground/10">
          {matches.map((v, i) => (
            <li
              key={v.name}
              id={`${listId}-${i}`}
              role="option"
              aria-selected={i === index}
              // `mousedown` : le clic ne doit pas retirer le focus de la zone de saisie avant l'insertion.
              onMouseDown={(e) => {
                e.preventDefault()
                insert(v)
              }}
              onMouseEnter={() => setIndex(i)}
              className={cn('grid cursor-default gap-0.5 rounded-md px-2 py-1 text-xs', i === index && 'bg-accent text-accent-foreground')}
            >
              <code className="font-mono font-medium">{`{{${v.name}${v.open ? '…' : ''}}}`}</code>
              <span className="text-muted-foreground">{v.description}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}

/** Compteur et alertes sous la zone de saisie. */
function PromptMeter({ value }: { value: string }) {
  const unknown = unknownVars(value)
  return (
    <div className="grid gap-1 text-xs text-muted-foreground">
      <span data-testid="prompt-tokens" className="tabular-nums">
        ≈ {nf(tokensOf(value))} jetons · {nf(value.length)} caractères
      </span>
      {unknown.length > 0 && (
        <span data-testid="prompt-unknown" className="flex items-start gap-1 text-state-waiting">
          <AlertTriangle className="mt-0.5 size-3 shrink-0" />
          <span>
            Variable{unknown.length > 1 ? 's' : ''} inconnue{unknown.length > 1 ? 's' : ''} : {unknown.map((u) => `{{${u}}}`).join(', ')}. Elle{unknown.length > 1 ? 's' : ''} sera{unknown.length > 1 ? 'ont' : ''} envoyée
            {unknown.length > 1 ? 's' : ''} telle{unknown.length > 1 ? 's' : ''} quelle{unknown.length > 1 ? 's' : ''} au modèle.
          </span>
        </span>
      )}
    </div>
  )
}

const SECTION_COLORS: Record<string, string> = { instructions: 'var(--viz-1)', rules: 'var(--viz-2)', memory: 'var(--viz-3)', skills: 'var(--viz-4)', tools: 'var(--viz-neutral)' }

/** Prompt système complet, tel que le moteur l'enverrait, avec le poids de chaque partie. */
function FinalPrompt({ agent, pipelineId, sample }: { agent: Agent; pipelineId: string | null; sample: string }) {
  const [preview, setPreview] = useState<PromptPreview | null>(null)
  const [tools, setTools] = useState<number | null>(null)
  const [error, setError] = useState<string | null>(null)

  // Recalculé peu après la dernière frappe.
  useEffect(() => {
    let cancelled = false
    const t = window.setTimeout(() => {
      api
        .promptPreview(agent, pipelineId, sample.trim() || null)
        .then((p) => {
          if (cancelled) return
          setPreview(p)
          setError(null)
        })
        .catch((e) => !cancelled && setError(errorMessage(e)))
    }, 350)
    return () => {
      cancelled = true
      window.clearTimeout(t)
    }
  }, [agent, pipelineId, sample])

  useEffect(() => {
    let cancelled = false
    void Promise.all([api.toolCatalog(agent.id), api.agentToolsGet(agent.id)])
      .then(([catalog, policy]) => !cancelled && setTools(policy ? catalog.filter((t) => policy.includes(t.name)).length : catalog.length))
      .catch(() => !cancelled && setTools(null))
    return () => {
      cancelled = true
    }
  }, [agent.id])

  if (error) return <p className="text-sm text-destructive">{error}</p>
  if (!preview) return <p className="text-sm text-muted-foreground">Calcul de l’aperçu…</p>

  const rows = [
    ...preview.sections.map((s) => ({ key: s.key, title: s.title, text: s.text as string | null, tokens: tokensOf(s.text) })),
    ...(tools ? [{ key: 'tools', title: `Définitions de ${tools} outil${tools > 1 ? 's' : ''}`, text: null, tokens: tools * TOOL_TOKENS }] : []),
  ]
  const total = rows.reduce((n, r) => n + r.tokens, 0)

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2" data-testid="prompt-final">
      <div className="grid gap-1">
        <div className="text-sm">
          <b className="tabular-nums">≈ {nf(total)} jetons</b> <span className="text-muted-foreground">envoyés à chaque appel du modèle, avant la consigne et l’historique</span>
        </div>
        <div className="flex h-2 gap-0.5 overflow-hidden rounded-full" role="img" aria-label={rows.map((r) => `${r.title} : ${nf(r.tokens)} jetons`).join(', ')}>
          {rows.map((r) => (
            <span key={r.key} title={`${r.title} : ≈ ${nf(r.tokens)} jetons`} style={{ width: `${(r.tokens / Math.max(1, total)) * 100}%`, background: SECTION_COLORS[r.key] }} />
          ))}
        </div>
      </div>
      {preview.unknown.length > 0 && (
        <p className="flex items-start gap-1 text-xs text-state-waiting">
          <AlertTriangle className="mt-0.5 size-3 shrink-0" /> Non remplacé : {preview.unknown.map((u) => `{{${u}}}`).join(', ')}
          {sample.trim() ? ' (introuvable dans la consigne d’exemple, ou variable inconnue).' : '.'}
        </p>
      )}
      <ul className="grid min-h-0 flex-1 content-start gap-1.5 overflow-y-auto pr-1">
        {rows.map((r) => (
          <li key={r.key} className="rounded-md border" data-testid="prompt-section">
            <details open={r.key === 'instructions'}>
              <summary className={cn('flex items-center gap-2 px-2 py-1.5 text-xs', r.text ? 'cursor-pointer' : 'cursor-default list-none')}>
                <span aria-hidden className="size-2 shrink-0 rounded-sm" style={{ background: SECTION_COLORS[r.key] }} />
                <span className="min-w-0 flex-1 font-medium">{r.title}</span>
                <span className="text-muted-foreground tabular-nums">
                  ≈ {nf(r.tokens)} jetons · {Math.round((r.tokens / Math.max(1, total)) * 100)} %
                </span>
              </summary>
              {r.text ? (
                <pre className="max-h-72 overflow-auto border-t bg-muted/30 p-2 font-mono text-[11px] leading-4 whitespace-pre-wrap">{r.text}</pre>
              ) : (
                <p className="border-t p-2 text-xs text-muted-foreground">Le nom, la description et les paramètres de chaque outil autorisé accompagnent chaque appel. Estimation : {TOOL_TOKENS} jetons par outil. Réduisez la liste dans « Outils autorisés ».</p>
              )}
            </details>
          </li>
        ))}
      </ul>
      <p className="text-xs text-muted-foreground">Les jetons sont estimés à partir de la longueur du texte (environ 4 caractères par jeton) ; le compte exact dépend du modèle.</p>
    </div>
  )
}

/** Essai du brouillon en cours, sans l'enregistrer. */
function QuickTest({ agent, sample, onSample }: { agent: Agent; sample: string; onSample: (v: string) => void }) {
  const [taskId, setTaskId] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const run = useRun(taskId)
  const active = run.status === 'running' || run.status === 'pending'

  const start = async () => {
    setBusy(true)
    setError(null)
    try {
      setTaskId((await api.agentTest(agent, sample, null)).id)
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2" data-testid="prompt-test">
      <div className="grid gap-1.5">
        <Label htmlFor="prompt-sample">Consigne d’essai</Label>
        <Textarea id="prompt-sample" rows={3} value={sample} placeholder="Ex. : Ajoute un endpoint /health qui renvoie la version." onChange={(e) => onSample(e.target.value)} />
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <Button size="sm" disabled={busy || active || !sample.trim() || !agent.model.trim()} onClick={() => void start()}>
          <Play className="size-3.5" /> {active ? 'Essai en cours…' : 'Lancer l’essai'}
        </Button>
        <span className="min-w-0 flex-1 text-xs text-muted-foreground">L’agent tourne seul, avec les instructions affichées à gauche, même non enregistrées. C’est un vrai appel au modèle : il consomme des jetons.</span>
      </div>
      {error && <p className="text-sm text-destructive">{error}</p>}
      <div className="min-h-0 flex-1 overflow-y-auto">{taskId && <RunCard title="Résultat" taskId={taskId} run={run} />}</div>
    </div>
  )
}

/**
 * Instructions d'un agent : complétion des variables, compteur de jetons, puis, dans la fenêtre
 * agrandie, aperçu du prompt réellement envoyé et essai immédiat du brouillon.
 */
export function PromptEditor({ agent, pipelineId, onChange }: { agent: Agent; pipelineId?: string | null; onChange: (prompt: string) => void }) {
  const agents = useAppStore((s) => s.agents)
  const [open, setOpen] = useState(false)
  const [tab, setTab] = useState('final')
  const [sample, setSample] = useState('')

  // Les autres agents sont proposés comme sources : « sortie:Nom ».
  const vars = useMemo<PromptVar[]>(
    () => [...PROMPT_VARS, ...agents.filter((a) => a.id !== agent.id).map((a) => ({ name: `sortie:${a.name}`, description: `Sortie de l’agent « ${a.name} », s’il a tourné avant celui-ci` }))],
    [agents, agent.id],
  )

  return (
    <div className="grid gap-1.5" data-testid="prompt-editor">
      <div className="flex items-center justify-between gap-2">
        <Label htmlFor="agent-prompt">Prompt système</Label>
        <Button type="button" size="xs" variant="outline" onClick={() => setOpen(true)} data-testid="prompt-open">
          <Eye className="size-3" /> Aperçu et essai
        </Button>
      </div>
      <PromptField id="agent-prompt" rows={5} value={agent.system_prompt} onChange={onChange} vars={vars} className="max-h-64" />
      <div className="flex flex-wrap items-start justify-between gap-x-3 gap-y-1">
        <PromptMeter value={agent.system_prompt} />
        <span className="flex shrink-0 items-center gap-1 text-xs text-muted-foreground">
          <Braces className="size-3" /> Tapez {'{{'} pour insérer une variable
        </span>
      </div>

      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="flex max-h-[92vh] flex-col sm:max-w-6xl">
          <DialogHeader>
            <DialogTitle>Instructions de {agent.name || 'l’agent'}</DialogTitle>
            <DialogDescription>Écrivez à gauche ; à droite, ce que le modèle recevra vraiment et un essai immédiat. Rien n’est enregistré tant que vous ne cliquez pas sur « Enregistrer » dans la fiche de l’agent.</DialogDescription>
          </DialogHeader>
          <div className="grid min-h-0 flex-1 gap-4 overflow-y-auto lg:grid-cols-2 lg:overflow-visible">
            <div className="flex min-h-0 flex-col gap-1.5">
              <Label htmlFor="agent-prompt-large">Prompt système</Label>
              <PromptField id="agent-prompt-large" rows={16} value={agent.system_prompt} onChange={onChange} vars={vars} className="max-h-[52vh] min-h-64" />
              <PromptMeter value={agent.system_prompt} />
              <details className="text-xs text-muted-foreground">
                <summary className="cursor-pointer">Variables disponibles</summary>
                <ul className="mt-1 grid gap-0.5">
                  {PROMPT_VARS.map((v) => (
                    <li key={v.name}>
                      <code className="font-mono text-foreground">{`{{${v.name}${v.open ? 'champ' : ''}}}`}</code> : {v.description}
                    </li>
                  ))}
                  <li>
                    <code className="font-mono text-foreground">{'{{sortie:Nom}}'}</code> : sortie d’un agent précédent précis, par son nom
                  </li>
                </ul>
              </details>
            </div>
            <Tabs value={tab} onValueChange={(v) => setTab(String(v))} className="flex min-h-0 flex-col">
              <TabsList>
                <TabsTrigger value="final">
                  <Eye className="size-3.5" /> Prompt final
                </TabsTrigger>
                <TabsTrigger value="test">
                  <FlaskConical className="size-3.5" /> Essai immédiat
                </TabsTrigger>
              </TabsList>
              <TabsContent value="final" className="flex min-h-0 flex-1 flex-col gap-2">
                <div className="grid gap-1">
                  <Label htmlFor="prompt-example" className="text-xs text-muted-foreground">
                    Consigne d’exemple (facultatif) : remplit {'{{tache}}'} et {'{{sortie}}'} dans l’aperçu
                  </Label>
                  <Textarea id="prompt-example" rows={2} value={sample} onChange={(e) => setSample(e.target.value)} />
                </div>
                {open && <FinalPrompt agent={agent} pipelineId={pipelineId ?? null} sample={sample} />}
              </TabsContent>
              <TabsContent value="test" className="flex min-h-0 flex-1 flex-col">
                <QuickTest agent={agent} sample={sample} onSample={setSample} />
              </TabsContent>
            </Tabs>
          </div>
        </DialogContent>
      </Dialog>
    </div>
  )
}
