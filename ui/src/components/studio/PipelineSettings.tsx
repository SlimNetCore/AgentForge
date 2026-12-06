import { Bot, Clock, Copy, SlidersHorizontal, Trash2 } from 'lucide-react'
import { useEffect, useState } from 'react'

import { FolderInput } from '@/components/FolderInput'
import { SimpleSelect } from '@/components/SimpleSelect'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import { Textarea } from '@/components/ui/textarea'
import { api, errorMessage } from '@/lib/api'
import type { Agent, Pipeline } from '@/lib/types'

// ---------------------------------------------------------------- paramètres d'entrée

export interface PipelineParam {
  key: string
  label: string
  type: 'text' | 'longtext' | 'number' | 'select'
  /** Choix possibles pour `select`, séparés par des virgules. */
  options?: string
  default?: string
  required?: boolean
}

const paramsKey = (pipelineId: string) => `pipeline_params:${pipelineId}`

export const loadParams = async (pipelineId: string): Promise<PipelineParam[]> =>
  (await api.settingsGet<{ params?: PipelineParam[] }>(paramsKey(pipelineId)))?.params ?? []

/** Ajoute les valeurs du formulaire à la consigne, sous une forme que les agents lisent sans ambiguïté. */
export function composeInput(input: string, params: PipelineParam[], values: Record<string, string>): string {
  const lines = params.filter((p) => (values[p.key] ?? '').trim()).map((p) => `- ${p.label || p.key} : ${values[p.key].trim()}`)
  if (lines.length === 0) return input
  return `${input.trim()}\n\n# Paramètres\n${lines.join('\n')}`.trim()
}

const TYPES = [
  { value: 'text' as const, label: 'Texte court' },
  { value: 'longtext' as const, label: 'Texte long' },
  { value: 'number' as const, label: 'Nombre' },
  { value: 'select' as const, label: 'Liste de choix' },
]

/** Champs du formulaire de lancement, rendus à partir des paramètres du pipeline. */
export function ParamFields({ params, values, onChange }: { params: PipelineParam[]; values: Record<string, string>; onChange: (v: Record<string, string>) => void }) {
  const set = (k: string, v: string) => onChange({ ...values, [k]: v })
  return (
    <>
      {params.map((p) => {
        const v = values[p.key] ?? ''
        const id = `param-${p.key}`
        return (
          <div key={p.key} className="grid gap-1.5">
            <Label htmlFor={id}>
              {p.label || p.key}
              {p.required && <span className="text-destructive"> *</span>}
            </Label>
            {p.type === 'longtext' ? (
              <Textarea id={id} rows={3} value={v} onChange={(e) => set(p.key, e.target.value)} />
            ) : p.type === 'select' ? (
              <SimpleSelect
                value={v || null}
                onChange={(x) => set(p.key, x)}
                placeholder="Choisir…"
                options={(p.options ?? '').split(',').map((o) => o.trim()).filter(Boolean).map((o) => ({ value: o, label: o }))}
              />
            ) : (
              <Input id={id} type={p.type === 'number' ? 'number' : 'text'} value={v} onChange={(e) => set(p.key, e.target.value)} />
            )}
          </div>
        )
      })}
    </>
  )
}

/** Éditeur des paramètres d'entrée d'un pipeline (formulaire affiché au lancement). */
export function ParamsDialog({ pipeline, onSaved }: { pipeline: Pipeline; onSaved: () => void }) {
  const [open, setOpen] = useState(false)
  const [params, setParams] = useState<PipelineParam[]>([])
  const [error, setError] = useState<string | null>(null)
  useEffect(() => {
    if (open) void loadParams(pipeline.id).then(setParams)
  }, [open, pipeline.id])
  const set = (i: number, patch: Partial<PipelineParam>) => setParams(params.map((p, k) => (k === i ? { ...p, ...patch } : p)))

  const save = async () => {
    setError(null)
    const clean = params.filter((p) => p.label.trim()).map((p, i) => ({ ...p, key: p.key || `p${i}_${Date.now()}` }))
    try {
      await api.settingsSet(paramsKey(pipeline.id), { params: clean })
      setOpen(false)
      onSaved()
    } catch (e) {
      setError(errorMessage(e))
    }
  }

  return (
    <>
      <Button size="sm" variant="outline" onClick={() => setOpen(true)}>
        <SlidersHorizontal className="size-3.5" /> Paramètres
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="max-h-[90vh] overflow-y-auto sm:max-w-3xl">
          <DialogHeader>
            <DialogTitle>Paramètres d’entrée — {pipeline.name}</DialogTitle>
            <DialogDescription>Ces champs forment le formulaire affiché au lancement. Leurs valeurs sont ajoutées à la consigne sous un titre « Paramètres ».</DialogDescription>
          </DialogHeader>
          <div className="grid gap-2">
            {params.length === 0 && <p className="text-sm text-muted-foreground">Aucun paramètre : le lancement ne demande qu’une consigne libre.</p>}
            {params.map((p, i) => (
              <div key={i} className="grid gap-2 rounded-md border p-2 sm:grid-cols-[1fr_10rem_1fr_auto_auto] sm:items-center">
                <Input value={p.label} placeholder="Libellé (ex. Public visé)" onChange={(e) => set(i, { label: e.target.value })} />
                <SimpleSelect value={p.type} onChange={(t) => set(i, { type: t })} options={TYPES} />
                {p.type === 'select' ? (
                  <Input value={p.options ?? ''} placeholder="Choix séparés par des virgules" onChange={(e) => set(i, { options: e.target.value })} />
                ) : (
                  <Input value={p.default ?? ''} placeholder="Valeur par défaut" onChange={(e) => set(i, { default: e.target.value })} />
                )}
                <label className="flex items-center gap-1.5 text-xs">
                  <Switch checked={!!p.required} onCheckedChange={(r) => set(i, { required: r })} /> Requis
                </label>
                <Button variant="ghost" size="icon" title="Retirer" onClick={() => setParams(params.filter((_, k) => k !== i))}>
                  <Trash2 className="size-4" />
                </Button>
              </div>
            ))}
          </div>
          {error && <p className="text-sm text-destructive">{error}</p>}
          <div className="flex gap-2">
            <Button variant="outline" onClick={() => setParams([...params, { key: '', label: '', type: 'text' }])}>
              Ajouter un paramètre
            </Button>
            <Button onClick={() => void save()}>Enregistrer</Button>
          </div>
        </DialogContent>
      </Dialog>
    </>
  )
}

// ---------------------------------------------------------------- mode d'exécution

interface PipelineMode {
  mode: 'graph' | 'harness'
  /** Agent dont l'orchestrateur reprend le modèle ; vide = celui du point d'entrée. */
  model_from: string | null
  max_turns: number
  max_minutes: number
  /** Budget propre au pipeline (0 = celui des Réglages). */
  budget_tokens: number
  budget_cost: number
}

/**
 * Mode d'exécution : « graphe fixe » déroule les agents dans l'ordre des liens, une fois chacun ; « harnais » : la
 * plateforme elle-même pilote le pipeline comme Claude Code ou OpenCode. Elle lit le pipeline, trouve son point d'entrée,
 * délègue aux agents, vérifie le travail réel et continue jusqu'à avoir fini. Les objectifs viennent des skills.
 */
export function ModeDialog({ pipeline, agents }: { pipeline: Pipeline; agents: Agent[] }) {
  const [open, setOpen] = useState(false)
  const [cfg, setCfg] = useState<PipelineMode>({ mode: 'graph', model_from: null, max_turns: 200, max_minutes: 180, budget_tokens: 0, budget_cost: 0 })
  const [error, setError] = useState<string | null>(null)
  const key = `pipeline_mode:${pipeline.id}`
  useEffect(() => {
    void api.settingsGet<Partial<PipelineMode>>(key).then((v) =>
      setCfg({ mode: v?.mode === 'harness' ? 'harness' : 'graph', model_from: v?.model_from ?? null, max_turns: v?.max_turns ?? 200, max_minutes: v?.max_minutes ?? 180, budget_tokens: v?.budget_tokens ?? 0, budget_cost: v?.budget_cost ?? 0 }),
    )
  }, [key, open])

  const save = async () => {
    setError(null)
    try {
      await api.settingsSet(key, {
        ...cfg,
        max_turns: Math.min(1000, Math.max(10, Math.round(cfg.max_turns) || 200)),
        max_minutes: Math.min(1440, Math.max(5, Math.round(cfg.max_minutes) || 180)),
        budget_tokens: Math.max(0, Math.round(cfg.budget_tokens) || 0),
        budget_cost: Math.max(0, Number(cfg.budget_cost) || 0),
      })
      setOpen(false)
    } catch (e) {
      setError(errorMessage(e))
    }
  }

  return (
    <>
      <Button size="sm" variant="outline" onClick={() => setOpen(true)} title="Mode d’exécution : graphe fixe ou harnais autonome">
        <Bot className="size-3.5" /> {cfg.mode === 'harness' ? 'Mode harnais ✓' : 'Mode'}
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="max-h-[90vh] overflow-y-auto sm:max-w-2xl">
          <DialogHeader>
            <DialogTitle>Mode d’exécution — {pipeline.name}</DialogTitle>
            <DialogDescription>Choisissez comment ce pipeline est exécuté au lancement.</DialogDescription>
          </DialogHeader>
          <div className="grid gap-3">
            <SimpleSelect
              value={cfg.mode}
              onChange={(mode) => setCfg({ ...cfg, mode })}
              options={[
                { value: 'graph' as const, label: 'Graphe fixe — chaque agent une fois, dans l’ordre des liens' },
                { value: 'harness' as const, label: 'Harnais — la plateforme pilote le pipeline jusqu’à ce que tout soit fait' },
              ]}
            />
            {cfg.mode === 'harness' && (
              <>
                <p className="rounded-md border p-2 text-xs text-muted-foreground">
                  La plateforme lit le pipeline (agents, rôles, skills, liens), repère son point d’entrée et pilote le travail : elle délègue aux agents (en parallèle quand c’est possible),
                  vérifie elle-même l’état réel (fichiers, recherche, compilation, tests), renvoie en correction ce qu’un relecteur refuse, et ne s’arrête que lorsque tout est fait. Les
                  objectifs sont ceux de vos skills. Elle utilise tous les outils (fichiers, recherche, commandes, git, web, serveurs MCP) ; les agents délégués gardent leurs propres outils :
                  vérifiez que ceux qui doivent écrire ont <code>fs_write</code> ou <code>fs_edit</code>.
                </p>
                <div className="grid gap-1.5">
                  <Label>Modèle de l’orchestrateur</Label>
                  <SimpleSelect
                    value={cfg.model_from ?? ''}
                    onChange={(v) => setCfg({ ...cfg, model_from: v || null })}
                    options={[{ value: '', label: 'Celui du point d’entrée détecté' }, ...agents.map((a) => ({ value: a.id, label: `Celui de ${a.name} (${a.model})` }))]}
                  />
                </div>
                <div className="grid gap-3 sm:grid-cols-2">
                  <div className="grid gap-1.5">
                    <Label htmlFor="mode-turns">Tours maximum de l’orchestrateur</Label>
                    <Input id="mode-turns" type="number" min={10} max={1000} value={cfg.max_turns} onChange={(e) => setCfg({ ...cfg, max_turns: Number(e.target.value) })} />
                  </div>
                  <div className="grid gap-1.5">
                    <Label htmlFor="mode-min">Durée maximale (minutes)</Label>
                    <Input id="mode-min" type="number" min={5} max={1440} value={cfg.max_minutes} onChange={(e) => setCfg({ ...cfg, max_minutes: Number(e.target.value) })} />
                  </div>
                </div>
                <p className="text-xs text-muted-foreground">Ces plafonds, et le budget de la tâche s’il est défini, protègent contre une boucle sans fin et contre un coût imprévu.</p>
              </>
            )}
            <div className="grid gap-1.5 rounded-md border p-2">
              <Label>Budget de ce pipeline par exécution (0 = celui des Réglages)</Label>
              <div className="grid gap-3 sm:grid-cols-2">
                <div className="grid gap-1.5">
                  <Label htmlFor="mode-btok" className="text-xs text-muted-foreground">Jetons maximum</Label>
                  <Input id="mode-btok" type="number" min={0} step={10000} value={cfg.budget_tokens} onChange={(e) => setCfg({ ...cfg, budget_tokens: Number(e.target.value) })} />
                </div>
                <div className="grid gap-1.5">
                  <Label htmlFor="mode-bcost" className="text-xs text-muted-foreground">Coût maximum ($)</Label>
                  <Input id="mode-bcost" type="number" min={0} step={0.5} value={cfg.budget_cost} onChange={(e) => setCfg({ ...cfg, budget_cost: Number(e.target.value) })} />
                </div>
              </div>
              <p className="text-xs text-muted-foreground">Une alerte apparaît dans le suivi dès 80 % ; l’exécution s’arrête avant l’agent suivant au-delà de 100 % (reprise possible).</p>
            </div>
          </div>
          {error && <p className="text-sm text-destructive">{error}</p>}
          <Button onClick={() => void save()}>Enregistrer</Button>
        </DialogContent>
      </Dialog>
    </>
  )
}

// ---------------------------------------------------------------- déclencheur

type TriggerType = 'manual' | 'schedule' | 'folder_watch' | 'webhook' | 'jira_poll' | 'slack' | 'email'
interface TriggerDraft {
  type: TriggerType
  every_minutes?: number | null
  at?: string | null
  input?: string
  path?: string
  jql?: string
  interval_secs?: number
  channel?: string
  keyword?: string
  reply?: boolean
  host?: string
  port?: number
  user?: string
  folder?: string
  from_contains?: string
  subject_contains?: string
}

/** Jeton du bot Slack, commun à tous les pipelines. */
const SLACK_KEY = 'connector:slack'
/** Mot de passe de la boîte aux lettres, propre au pipeline. */
const emailKey = (pipelineId: string) => `trigger:email:${pipelineId}`

const TRIGGERS: { value: TriggerType; label: string }[] = [
  { value: 'manual', label: 'Manuel uniquement' },
  { value: 'schedule', label: 'Planifié' },
  { value: 'folder_watch', label: 'Nouveau fichier dans un dossier' },
  { value: 'webhook', label: 'Webhook (requête HTTP, Teams, Zapier…)' },
  { value: 'slack', label: 'Message dans un canal Slack' },
  { value: 'email', label: 'E-mail reçu (IMAP)' },
  { value: 'jira_poll', label: 'Tickets Jira (JQL)' },
]

export const triggerLabel = (trigger: unknown): string => {
  const t = (trigger as TriggerDraft | null)?.type
  return TRIGGERS.find((x) => x.value === t)?.label ?? 'Manuel uniquement'
}

/** Choix du déclencheur automatique d'un pipeline. */
export function TriggerDialog({ pipeline, onSaved }: { pipeline: Pipeline; onSaved: () => void }) {
  const [open, setOpen] = useState(false)
  const [t, setT] = useState<TriggerDraft>({ type: 'manual' })
  const [hook, setHook] = useState<{ port: number; has_token: boolean } | null>(null)
  const [token, setToken] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  // Secrets : seule leur présence est connue ; une saisie les remplace.
  const [stored, setStored] = useState({ slack: false, email: false })
  const [slackToken, setSlackToken] = useState('')
  const [password, setPassword] = useState('')
  const [check, setCheck] = useState<{ ok: boolean; text: string } | null>(null)
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState<{ at: string; error: string } | null>(null)

  useEffect(() => {
    if (!open) return
    const cur = pipeline.trigger as TriggerDraft | null
    setT(cur && TRIGGERS.some((x) => x.value === cur.type) ? cur : { type: 'manual' })
    setToken(null)
    setSlackToken('')
    setPassword('')
    setCheck(null)
    setError(null)
    void api.webhookInfo().then(setHook).catch(() => setHook(null))
    void Promise.all([api.secretExists(SLACK_KEY), api.secretExists(emailKey(pipeline.id))])
      .then(([slack, email]) => setStored({ slack, email }))
      .catch(() => setStored({ slack: false, email: false }))
    void api.triggerStatus(pipeline.id).then(setFailure).catch(() => setFailure(null))
    // Pipeline.id seulement : une relecture identique ne doit pas effacer le jeton ou le mot de passe en cours de saisie.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, pipeline.id])

  /** Enregistre le jeton ou le mot de passe saisi, s'il y en a un. */
  const storeSecrets = async () => {
    if (t.type === 'slack' && slackToken.trim()) {
      await api.secretSet(SLACK_KEY, slackToken.trim())
      setSlackToken('')
      setStored((s) => ({ ...s, slack: true }))
    }
    if (t.type === 'email' && password) {
      await api.secretSet(emailKey(pipeline.id), password)
      setPassword('')
      setStored((s) => ({ ...s, email: true }))
    }
  }

  const tryOut = (fn: () => Promise<string>) => {
    setBusy(true)
    setCheck(null)
    fn()
      .then((text) => setCheck({ ok: true, text }))
      .catch((e) => setCheck({ ok: false, text: errorMessage(e) }))
      .finally(() => setBusy(false))
  }

  const save = async () => {
    setError(null)
    try {
      const trigger: TriggerDraft =
        t.type === 'schedule'
          ? { type: 'schedule', every_minutes: t.every_minutes || null, at: t.at?.trim() || null, input: t.input ?? '' }
          : t.type === 'folder_watch'
            ? { type: 'folder_watch', path: (t.path ?? '').trim() }
            : t.type === 'jira_poll'
              ? { type: 'jira_poll', jql: (t.jql ?? '').trim(), interval_secs: t.interval_secs || 60 }
              : t.type === 'slack'
                ? { type: 'slack', channel: (t.channel ?? '').trim(), keyword: (t.keyword ?? '').trim(), reply: t.reply ?? true }
                : t.type === 'email'
                  ? {
                      type: 'email',
                      host: (t.host ?? '').trim(),
                      port: t.port || 993,
                      user: (t.user ?? '').trim(),
                      folder: (t.folder ?? '').trim() || 'INBOX',
                      from_contains: (t.from_contains ?? '').trim(),
                      subject_contains: (t.subject_contains ?? '').trim(),
                    }
                  : { type: t.type }
      if (trigger.type === 'schedule' && !trigger.every_minutes && !trigger.at) throw 'Indiquez un intervalle ou une heure.'
      if (trigger.type === 'schedule' && !(trigger.input ?? '').trim()) throw 'Indiquez la consigne à exécuter.'
      if (trigger.type === 'folder_watch' && !trigger.path) throw 'Indiquez le dossier à surveiller.'
      if (trigger.type === 'jira_poll' && !trigger.jql) throw 'Indiquez la requête JQL.'
      if (trigger.type === 'slack' && !trigger.channel) throw 'Indiquez l’identifiant du canal Slack.'
      if (trigger.type === 'slack' && !stored.slack && !slackToken.trim()) throw 'Indiquez le jeton du bot Slack.'
      if (trigger.type === 'email' && (!trigger.host || !trigger.user)) throw 'Indiquez le serveur IMAP et l’identifiant de la boîte.'
      if (trigger.type === 'email' && !stored.email && !password) throw 'Indiquez le mot de passe de la boîte.'
      await storeSecrets()
      await api.pipelineUpdate({ ...pipeline, trigger })
      setOpen(false)
      onSaved()
    } catch (e) {
      setError(errorMessage(e))
    }
  }

  const url = hook ? `http://127.0.0.1:${hook.port}/hook/${pipeline.id}` : ''
  const curl = `curl -X POST ${url} -H "X-AgentForge-Token: ${token ?? '<votre jeton>'}" --data "Votre consigne"`

  return (
    <>
      <Button size="sm" variant="outline" title={`Déclencheur : ${triggerLabel(pipeline.trigger)}`} onClick={() => setOpen(true)}>
        <Clock className="size-3.5" /> Déclencheur
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="max-h-[90vh] overflow-y-auto sm:max-w-2xl">
          <DialogHeader>
            <DialogTitle>Déclencheur — {pipeline.name}</DialogTitle>
            <DialogDescription>Le pipeline doit être « Actif » et l’application ouverte (ou le serveur lancé) pour qu’un déclencheur automatique parte.</DialogDescription>
          </DialogHeader>
          <div className="grid gap-3">
            {failure && (
              <p className="rounded-md border border-state-error/40 bg-state-error/10 p-2 text-xs text-state-error" data-testid="trigger-failure">
                Dernier passage en échec ({new Date(failure.at).toLocaleString('fr-FR')}) : {failure.error}
              </p>
            )}
            <div className="grid gap-1.5">
              <Label>Type</Label>
              <SimpleSelect<TriggerType> value={t.type} onChange={(type) => setT({ ...t, type })} options={TRIGGERS} />
            </div>

            {t.type === 'schedule' && (
              <>
                <div className="grid grid-cols-2 gap-3">
                  <div className="grid gap-1.5">
                    <Label htmlFor="tr-every">Toutes les (minutes)</Label>
                    <Input id="tr-every" type="number" min={1} value={t.every_minutes ?? ''} placeholder="ex. 60" onChange={(e) => setT({ ...t, every_minutes: e.target.value ? Math.max(1, Number(e.target.value)) : null })} />
                  </div>
                  <div className="grid gap-1.5">
                    <Label htmlFor="tr-at">Et/ou chaque jour à</Label>
                    <Input id="tr-at" type="time" value={t.at ?? ''} onChange={(e) => setT({ ...t, at: e.target.value })} />
                  </div>
                </div>
                <div className="grid gap-1.5">
                  <Label htmlFor="tr-input">Consigne exécutée à chaque lancement</Label>
                  <Textarea id="tr-input" rows={3} value={t.input ?? ''} onChange={(e) => setT({ ...t, input: e.target.value })} />
                </div>
                <p className="text-xs text-muted-foreground">L’intervalle est compté à partir de l’ouverture de l’application. L’heure fixe part dans les 10 minutes qui suivent, une fois par jour.</p>
              </>
            )}

            {t.type === 'folder_watch' && (
              <div className="grid gap-1.5">
                <Label>Dossier surveillé</Label>
                <FolderInput value={t.path ?? ''} onChange={(path) => setT({ ...t, path })} placeholder="C:/boite-de-depot" />
                <p className="text-xs text-muted-foreground">
                  Chaque fichier nouveau ou modifié lance une exécution ; son chemin (et son contenu s’il est textuel et petit) est passé en consigne. Les fichiers déjà présents ne déclenchent rien. Vérifié toutes les 20 secondes, sans les sous-dossiers.
                </p>
              </div>
            )}

            {t.type === 'jira_poll' && (
              <div className="grid grid-cols-[1fr_9rem] gap-3">
                <div className="grid gap-1.5">
                  <Label htmlFor="tr-jql">Requête JQL</Label>
                  <Input id="tr-jql" value={t.jql ?? ''} placeholder='project = PROJ AND status = "À faire"' onChange={(e) => setT({ ...t, jql: e.target.value })} />
                </div>
                <div className="grid gap-1.5">
                  <Label htmlFor="tr-int">Toutes les (s)</Label>
                  <Input id="tr-int" type="number" min={20} value={t.interval_secs ?? 60} onChange={(e) => setT({ ...t, interval_secs: Math.max(20, Number(e.target.value)) })} />
                </div>
                <p className="col-span-2 text-xs text-muted-foreground">Jira doit être configuré dans Paramètres. Un ticket déjà traité n’est pas relancé.</p>
              </div>
            )}

            {t.type === 'slack' && (
              <div className="grid gap-3" data-testid="trigger-slack">
                <div className="grid grid-cols-2 gap-3">
                  <div className="grid gap-1.5">
                    <Label htmlFor="tr-channel">Identifiant du canal</Label>
                    <Input id="tr-channel" className="font-mono text-xs" value={t.channel ?? ''} placeholder="C0123ABCDEF" onChange={(e) => setT({ ...t, channel: e.target.value })} />
                  </div>
                  <div className="grid gap-1.5">
                    <Label htmlFor="tr-keyword">Mot-clé exigé (facultatif)</Label>
                    <Input id="tr-keyword" value={t.keyword ?? ''} placeholder="ex. @agent" onChange={(e) => setT({ ...t, keyword: e.target.value })} />
                  </div>
                </div>
                <div className="grid gap-1.5">
                  <Label htmlFor="tr-slack-token">Jeton du bot (xoxb-…)</Label>
                  <Input
                    id="tr-slack-token"
                    type="password"
                    autoComplete="off"
                    className="font-mono text-xs"
                    value={slackToken}
                    placeholder={stored.slack ? 'Un jeton est enregistré — saisir pour le remplacer' : 'xoxb-…'}
                    onChange={(e) => setSlackToken(e.target.value)}
                  />
                  <p className="text-xs text-muted-foreground">Gardé dans le trousseau du système, commun à tous les pipelines.</p>
                </div>
                <label className="flex items-center gap-2 text-sm">
                  <Switch checked={t.reply ?? true} onCheckedChange={(reply) => setT({ ...t, reply })} />
                  Répondre dans le fil du message avec le résultat
                </label>
                <div className="flex flex-wrap items-center gap-2">
                  <Button size="sm" variant="outline" disabled={busy || !(t.channel ?? '').trim() || (!stored.slack && !slackToken.trim())} onClick={() => tryOut(async () => (await storeSecrets(), api.triggerSlackTest((t.channel ?? '').trim())))}>
                    {busy ? 'Essai…' : 'Tester l’accès au canal'}
                  </Button>
                  {check && <span className={`text-xs ${check.ok ? 'text-state-success' : 'text-destructive'}`}>{check.text}</span>}
                </div>
                <p className="text-xs text-muted-foreground">
                  Créez une application Slack avec les droits <code>channels:history</code> (ou <code>groups:history</code> pour un canal privé) et <code>chat:write</code>, installez-la, puis invitez le bot dans le canal. L’identifiant du canal se
                  lit dans « Afficher les détails du canal ». Le canal est lu une fois par minute ; les messages déjà présents, ceux des bots et les réponses dans un fil ne déclenchent rien.
                </p>
              </div>
            )}

            {t.type === 'email' && (
              <div className="grid gap-3" data-testid="trigger-email">
                <div className="grid grid-cols-[1fr_6rem] gap-3">
                  <div className="grid gap-1.5">
                    <Label htmlFor="tr-host">Serveur IMAP</Label>
                    <Input id="tr-host" className="font-mono text-xs" value={t.host ?? ''} placeholder="imap.gmail.com" onChange={(e) => setT({ ...t, host: e.target.value })} />
                  </div>
                  <div className="grid gap-1.5">
                    <Label htmlFor="tr-port">Port</Label>
                    <Input id="tr-port" type="number" min={1} max={65535} value={t.port ?? 993} onChange={(e) => setT({ ...t, port: Number(e.target.value) || 993 })} />
                  </div>
                </div>
                <div className="grid grid-cols-2 gap-3">
                  <div className="grid gap-1.5">
                    <Label htmlFor="tr-user">Identifiant (adresse e-mail)</Label>
                    <Input id="tr-user" autoComplete="off" value={t.user ?? ''} placeholder="support@exemple.fr" onChange={(e) => setT({ ...t, user: e.target.value })} />
                  </div>
                  <div className="grid gap-1.5">
                    <Label htmlFor="tr-pass">Mot de passe</Label>
                    <Input
                      id="tr-pass"
                      type="password"
                      autoComplete="new-password"
                      value={password}
                      placeholder={stored.email ? 'Enregistré — saisir pour le remplacer' : 'Mot de passe d’application'}
                      onChange={(e) => setPassword(e.target.value)}
                    />
                  </div>
                </div>
                <div className="grid grid-cols-3 gap-3">
                  <div className="grid gap-1.5">
                    <Label htmlFor="tr-folder">Dossier</Label>
                    <Input id="tr-folder" value={t.folder ?? 'INBOX'} onChange={(e) => setT({ ...t, folder: e.target.value })} />
                  </div>
                  <div className="grid gap-1.5">
                    <Label htmlFor="tr-from">Expéditeur contient</Label>
                    <Input id="tr-from" value={t.from_contains ?? ''} placeholder="facultatif" onChange={(e) => setT({ ...t, from_contains: e.target.value })} />
                  </div>
                  <div className="grid gap-1.5">
                    <Label htmlFor="tr-subject">Objet contient</Label>
                    <Input id="tr-subject" value={t.subject_contains ?? ''} placeholder="facultatif" onChange={(e) => setT({ ...t, subject_contains: e.target.value })} />
                  </div>
                </div>
                <div className="flex flex-wrap items-center gap-2">
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={busy || !(t.host ?? '').trim() || !(t.user ?? '').trim() || (!stored.email && !password)}
                    onClick={() => tryOut(() => api.triggerEmailTest({ pipelineId: pipeline.id, host: (t.host ?? '').trim(), port: t.port || 993, user: (t.user ?? '').trim(), folder: (t.folder ?? '').trim() || 'INBOX', password: password || null }))}
                  >
                    {busy ? 'Connexion…' : 'Tester la connexion'}
                  </Button>
                  {check && <span className={`text-xs ${check.ok ? 'text-state-success' : 'text-destructive'}`}>{check.text}</span>}
                </div>
                <p className="text-xs text-muted-foreground">
                  Connexion chiffrée (TLS, port 993). Chaque nouveau message lance une exécution : expéditeur, objet et texte sont passés en consigne (les pièces jointes sont ignorées). La boîte est lue une fois par minute, en lecture seule : rien
                  n’est marqué comme lu ni déplacé, et les messages déjà présents ne déclenchent rien. Gmail, Outlook et la plupart des fournisseurs exigent un « mot de passe d’application » ; il est gardé dans le trousseau du système.
                </p>
              </div>
            )}

            {t.type === 'webhook' && (
              <div className="grid gap-2 rounded-md border p-3 text-sm">
                <div>
                  Adresse : <code className="text-xs">{url || '—'}</code>
                </div>
                <div className="flex flex-wrap items-center gap-2">
                  <span>{hook?.has_token || token ? 'Un jeton est défini.' : 'Aucun jeton : le webhook refuse tout tant qu’il n’y en a pas.'}</span>
                  <Button size="sm" variant="outline" onClick={() => void api.webhookTokenGenerate().then(setToken).catch((e) => setError(errorMessage(e)))}>
                    {hook?.has_token || token ? 'Remplacer le jeton' : 'Créer un jeton'}
                  </Button>
                </div>
                {token && (
                  <div className="rounded bg-state-waiting/10 p-2 text-xs text-state-waiting">
                    Jeton (affiché une seule fois, commun à tous les pipelines) : <code className="break-all">{token}</code>
                  </div>
                )}
                <div className="flex items-start gap-2">
                  <pre className="min-w-0 flex-1 overflow-x-auto rounded bg-black/30 p-2 text-xs">{curl}</pre>
                  <Button size="icon" variant="ghost" title="Copier" onClick={() => void navigator.clipboard.writeText(curl)}>
                    <Copy className="size-4" />
                  </Button>
                </div>
                <p className="text-xs text-muted-foreground">Le corps de la requête devient la consigne. Le serveur n’écoute que sur cette machine (127.0.0.1) ; enregistrez pour activer ce déclencheur.</p>
                <p className="text-xs text-muted-foreground">
                  Depuis l’extérieur (Teams via Power Automate, Zapier, GitHub…) : lancez AgentForge en mode serveur et appelez <code>POST /api/hooks/{pipeline.id}</code> avec le même jeton. Il ne donne accès qu’au lancement des pipelines à
                  déclencheur webhook, pas au reste de l’API.
                </p>
              </div>
            )}
          </div>
          {error && <p className="text-sm text-destructive">{error}</p>}
          <div>
            <Button onClick={() => void save()}>Enregistrer</Button>
          </div>
        </DialogContent>
      </Dialog>
    </>
  )
}
