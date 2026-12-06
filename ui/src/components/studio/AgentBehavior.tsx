import { useEffect, useMemo, useState } from 'react'

import { SimpleSelect } from '@/components/SimpleSelect'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import { Textarea } from '@/components/ui/textarea'
import { api, errorMessage } from '@/lib/api'
import { modelLabel, PROVIDERS } from '@/lib/providers'
import type { Agent, AgentOptions, LlmProvider } from '@/lib/types'
import { cn } from '@/lib/utils'

const DEFAULTS: AgentOptions = { delegates: [], ask_user: false, confirm_tools: [], retries: 0, timeout_secs: 0, light_model: null, fallback_provider: null, fallback_model: null, output_schema: null }

/** Outils qui agissent hors de l'application ou de façon difficile à annuler : proposés en premier pour la confirmation. */
const RISKY = ['shell_run', 'git_push', 'pr_create', 'pr_comment', 'pr_line_comment', 'issue_comment', 'issue_transition', 'issue_create_subtask', 'git_commit', 'run_tests', 'fs_write']

const RETRIES = [
  { value: '0', label: 'Aucune' },
  { value: '1', label: '1 nouvelle tentative' },
  { value: '2', label: '2 nouvelles tentatives' },
  { value: '3', label: '3 nouvelles tentatives' },
]

/** Comportement de l'agent : délégation à d'autres agents, question à l'humain, actions à confirmer, reprises, délai. */
export function AgentBehavior({ agent, agents, toolsVersion }: { agent: Agent; agents: Agent[]; toolsVersion: number }) {
  const [opts, setOpts] = useState<AgentOptions>(DEFAULTS)
  const [catalog, setCatalog] = useState<string[]>([])
  const [models, setModels] = useState<string[]>([])
  useEffect(() => {
    let cancelled = false
    void api.llmModels(agent.provider).then((m) => !cancelled && setModels(m)).catch(() => undefined)
    return () => {
      cancelled = true
    }
  }, [agent.provider])
  // Modèles du fournisseur de secours.
  const [fallbackModels, setFallbackModels] = useState<string[]>([])
  useEffect(() => {
    if (!opts.fallback_provider) return setFallbackModels([])
    let cancelled = false
    void api.llmModels(opts.fallback_provider).then((m) => !cancelled && setFallbackModels(m)).catch(() => undefined)
    return () => {
      cancelled = true
    }
  }, [opts.fallback_provider])
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    void Promise.all([api.agentOptionsGet(agent.id), api.toolCatalog(agent.id)])
      .then(([o, c]) => {
        if (cancelled) return
        setOpts({ ...DEFAULTS, ...o })
        setCatalog(c.map((t) => t.name))
      })
      .catch((e) => !cancelled && setError(errorMessage(e)))
    return () => {
      cancelled = true
    }
  }, [agent.id, toolsVersion])

  const save = (patch: Partial<AgentOptions>) => {
    const next = { ...opts, ...patch }
    setOpts(next)
    setError(null)
    api.agentOptionsSet(agent.id, next).catch((e) => setError(errorMessage(e)))
  }
  const toggle = (list: string[], id: string) => (list.includes(id) ? list.filter((x) => x !== id) : [...list, id])

  const others = agents.filter((a) => a.id !== agent.id)
  const confirmable = [...RISKY.filter((t) => catalog.includes(t)), ...catalog.filter((t) => !RISKY.includes(t))]
  const ollama = agent.provider === 'ollama'

  return (
    <div className="grid gap-3">
      <Label>Comportement</Label>
      {ollama && <p className="text-xs text-state-waiting">Délégation, questions et confirmations ne sont pas disponibles avec Ollama (tous ses modèles ne gèrent pas les outils).</p>}

      <div className="grid gap-1.5">
        <span className="text-xs font-medium text-muted-foreground">Peut déléguer à</span>
        {others.length === 0 ? (
          <p className="text-xs text-muted-foreground">Aucun autre agent.</p>
        ) : (
          <div className="flex flex-wrap gap-1.5">
            {others.map((a) => (
              <button
                key={a.id}
                type="button"
                title={a.role}
                onClick={() => save({ delegates: toggle(opts.delegates, a.id) })}
                className={cn('rounded-md border px-2 py-0.5 text-xs', opts.delegates.includes(a.id) ? 'border-primary bg-primary/15' : 'text-muted-foreground hover:bg-accent/50')}
              >
                {a.name}
              </button>
            ))}
          </div>
        )}
        <p className="text-xs text-muted-foreground">
          {opts.delegates.length === 0
            ? 'Cet agent travaille seul. Cochez des agents pour en faire un superviseur qui leur confie des sous-tâches.'
            : 'Superviseur : il confie des sous-tâches à ces agents et intègre leurs résultats (3 niveaux de délégation au plus).'}
        </p>
      </div>

      <label className="flex items-start gap-2 text-sm">
        <Switch checked={opts.ask_user} onCheckedChange={(ask_user) => save({ ask_user })} />
        <span>
          Peut vous poser une question
          <span className="block text-xs text-muted-foreground">L’exécution se met en pause jusqu’à votre réponse. À éviter pour les pipelines planifiés ou évalués.</span>
        </span>
      </label>

      <div className="grid gap-1.5">
        <span className="text-xs font-medium text-muted-foreground">Actions à faire confirmer</span>
        {confirmable.length === 0 ? (
          <p className="text-xs text-muted-foreground">Aucun outil disponible pour cet agent.</p>
        ) : (
          <div className="flex flex-wrap gap-1.5">
            {confirmable.map((t) => (
              <button
                key={t}
                type="button"
                onClick={() => save({ confirm_tools: toggle(opts.confirm_tools, t) })}
                className={cn('rounded-md border px-2 py-0.5 font-mono text-xs', opts.confirm_tools.includes(t) ? 'border-orange-400 bg-orange-500/15' : 'text-muted-foreground hover:bg-accent/50')}
              >
                {t}
              </button>
            ))}
          </div>
        )}
        <p className="text-xs text-muted-foreground">Chaque appel d’un outil coché attend votre accord : vous voyez l’action et ses arguments, et pouvez refuser avec une raison.</p>
      </div>

      <div className="grid grid-cols-2 gap-3">
        <div className="grid gap-1.5">
          <span className="text-xs font-medium text-muted-foreground">En cas d’échec</span>
          <SimpleSelect value={String(opts.retries)} onChange={(v) => save({ retries: Number(v) })} options={RETRIES} />
        </div>
        <div className="grid gap-1.5">
          <label htmlFor="agent-timeout" className="text-xs font-medium text-muted-foreground">
            Durée max. par tentative (s, 0 = sans limite)
          </label>
          <Input id="agent-timeout" type="number" min={0} step={30} key={opts.timeout_secs} defaultValue={opts.timeout_secs} onBlur={(e) => save({ timeout_secs: Math.max(0, Number(e.target.value)) })} />
        </div>
      </div>
      <div className="grid gap-1.5">
        <span className="text-xs font-medium text-muted-foreground">Modèle léger (plan et résumés d’historique)</span>
        <SimpleSelect
          value={opts.light_model ?? ''}
          onChange={(v) => save({ light_model: v || null })}
          options={[{ value: '', label: `Le même que l’agent (${modelLabel(agent.model)})` }, ...models.filter((m) => m !== agent.model).map((m) => ({ value: m, label: modelLabel(m) }))]}
        />
        <p className="text-xs text-muted-foreground">Le plan initial et les résumés qui compactent un long historique sont des appels courts, sans outils : un modèle plus léger du même fournisseur les fait pour une fraction du prix. Le travail de l’agent, lui, reste sur son modèle.</p>
      </div>
      <div className="grid gap-1.5" data-testid="fallback-model">
        <span className="text-xs font-medium text-muted-foreground">Modèle de secours (si le fournisseur est en panne)</span>
        <div className="grid grid-cols-2 gap-2">
          <SimpleSelect
            value={opts.fallback_provider ?? ''}
            onChange={(v) => save({ fallback_provider: (v || null) as LlmProvider | null, fallback_model: null })}
            options={[{ value: '', label: 'Aucun' }, ...PROVIDERS.map((p) => ({ value: p.value as string, label: p.label }))]}
          />
          {opts.fallback_provider && (
            <SimpleSelect
              value={opts.fallback_model ?? ''}
              onChange={(v) => save({ fallback_model: v || null })}
              placeholder="Choisir un modèle…"
              options={fallbackModels.filter((m) => !(opts.fallback_provider === agent.provider && m === agent.model)).map((m) => ({ value: m, label: modelLabel(m) }))}
            />
          )}
        </div>
        <p className="text-xs text-muted-foreground">
          {opts.fallback_provider && !opts.fallback_model
            ? 'Choisissez le modèle : sans lui, le repli reste inactif.'
            : 'Si le fournisseur de l’agent échoue (erreur, clé absente, délai dépassé, refus de répondre), l’agent est relancé une fois sur ce modèle, après ses nouvelles tentatives. Le repli apparaît dans le suivi de l’exécution.'}
        </p>
      </div>
      <OutputSchema key={agent.id} value={opts.output_schema ?? ''} onSave={(v) => save({ output_schema: v || null })} />
      {error && <p className="text-xs text-destructive">{error}</p>}
    </div>
  )
}

const SCHEMA_EXAMPLE = `{
  "type": "object",
  "required": ["resume", "priorite", "taches"],
  "properties": {
    "resume": { "type": "string" },
    "priorite": { "enum": ["basse", "moyenne", "haute"] },
    "taches": {
      "type": "array",
      "items": {
        "type": "object",
        "required": ["titre"],
        "properties": { "titre": { "type": "string" }, "jours": { "type": "number" } }
      }
    }
  }
}`

/** Sortie structurée : schéma JSON que la réponse finale de l'agent doit respecter. */
function OutputSchema({ value, onSave }: { value: string; onSave: (schema: string) => void }) {
  const [text, setText] = useState(value)
  useEffect(() => setText(value), [value])
  const problem = useMemo(() => {
    if (!text.trim()) return null
    try {
      const v: unknown = JSON.parse(text)
      return v && typeof v === 'object' && !Array.isArray(v) ? null : 'Le schéma doit être un objet JSON.'
    } catch (e) {
      return `JSON illisible : ${e instanceof Error ? e.message : String(e)}`
    }
  }, [text])
  const dirty = text.trim() !== value.trim()
  return (
    <div className="grid gap-1.5" data-testid="output-schema">
      <span className="text-xs font-medium text-muted-foreground">Sortie structurée (schéma JSON de la réponse)</span>
      <Textarea className="min-h-24 font-mono text-xs" spellCheck={false} placeholder="Vide : réponse libre." aria-label="Schéma JSON de la réponse" value={text} onChange={(e) => setText(e.target.value)} />
      <div className="flex flex-wrap items-center gap-2">
        <Button size="sm" className="h-7" disabled={!dirty || !!problem} onClick={() => onSave(text.trim())}>
          Enregistrer le schéma
        </Button>
        {!text.trim() && (
          <Button size="sm" variant="outline" className="h-7" onClick={() => setText(SCHEMA_EXAMPLE)}>
            Insérer un exemple
          </Button>
        )}
        {value && (
          <Button size="sm" variant="ghost" className="h-7" onClick={() => onSave('')}>
            Retirer
          </Button>
        )}
        {problem && <span className="text-xs text-destructive">{problem}</span>}
        {!problem && value && !dirty && <span className="text-xs text-state-success">Schéma actif</span>}
      </div>
      <p className="text-xs text-muted-foreground">
        L’agent doit rendre un JSON conforme (types, champs obligatoires, listes de valeurs). Une réponse non conforme lui est renvoyée avec la liste des écarts, deux fois au plus ; les agents suivants reçoivent le JSON seul, sans texte autour.
      </p>
    </div>
  )
}
