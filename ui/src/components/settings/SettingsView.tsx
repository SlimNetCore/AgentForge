import { Check, KeyRound, Plug, Zap } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'

import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import { FolderInput } from '@/components/FolderInput'
import { McpCard } from './McpCard'
import { BackupCard } from './BackupCard'
import { FilesCard } from './FilesCard'
import { ConnectionsCard } from './ConnectionsCard'
import { usePrefs } from '@/stores/prefs'
import { SandboxCard, WebCard } from './AccessCards'
import { TelemetryCard } from './TelemetryCard'
import { TeamCard } from '@/components/team/TeamCard'
import { useCan, useSession } from '@/stores/session'
import { notificationsEnabled, notify, setNotificationsEnabled } from '@/lib/notify'
import { api, errorMessage } from '@/lib/api'
import type { LlmProvider } from '@/lib/types'

/** Champ « secret » : stocké dans le trousseau de l'OS, jamais relu par l'IHM. */
function SecretField({ label, secretKey, placeholder }: { label: string; secretKey: string; placeholder?: string }) {
  const [exists, setExists] = useState(false)
  const [value, setValue] = useState('')
  const [error, setError] = useState<string | null>(null)

  const refresh = useCallback(async () => setExists(await api.secretExists(secretKey)), [secretKey])
  useEffect(() => {
    void refresh()
  }, [refresh])

  const save = async () => {
    setError(null)
    try {
      await api.secretSet(secretKey, value)
      setValue('')
      await refresh()
    } catch (e) {
      setError(errorMessage(e))
    }
  }

  return (
    <div className="grid gap-1.5">
      <Label className="flex items-center gap-2">
        <KeyRound className="size-3.5" /> {label}
        {exists && <Badge variant="outline" className="text-state-success">enregistré</Badge>}
      </Label>
      <div className="flex gap-2">
        <Input type="password" autoComplete="off" value={value} placeholder={exists ? '•••••••• (remplacer)' : placeholder} onChange={(e) => setValue(e.target.value)} />
        <Button variant="outline" disabled={!value} onClick={() => void save()}>
          Enregistrer
        </Button>
        {exists && (
          <Button variant="ghost" onClick={() => void api.secretDelete(secretKey).then(refresh)}>
            Effacer
          </Button>
        )}
      </div>
      {error && <p className="text-xs text-destructive">{error}</p>}
    </div>
  )
}

/** Test d'accès à un fournisseur LLM : clé valide / serveur joignable, et nombre de modèles. */
function LlmTest({ provider }: { provider: LlmProvider }) {
  const [state, setState] = useState<{ ok: boolean; text: string } | 'loading' | null>(null)
  const test = async () => {
    setState('loading')
    try {
      const models = await api.llmModels(provider)
      setState({ ok: true, text: `Connexion réussie — ${models.length} modèle(s) disponible(s)` })
    } catch (e) {
      setState({ ok: false, text: errorMessage(e) })
    }
  }
  return (
    <div className="flex flex-wrap items-center gap-2">
      <Button variant="outline" size="sm" disabled={state === 'loading'} onClick={() => void test()}>
        <Zap className="size-3.5" /> {state === 'loading' ? 'Test…' : 'Tester la connexion'}
      </Button>
      {state && state !== 'loading' && <span className={`text-sm ${state.ok ? 'text-state-success' : 'text-destructive'}`}>{state.text}</span>}
    </div>
  )
}

interface FieldDef {
  key: string
  label: string
  placeholder?: string
}

type ConnectorKind = 'jira' | 'gitlab' | 'github' | 'confluence'

/** Carte de connecteur : champs non secrets (table settings) + jeton (trousseau) + test. */
function ConnectorCard({
  id,
  title,
  description,
  fields,
  tokenLabel,
  testable,
}: {
  id: string
  title: string
  description: string
  fields: FieldDef[]
  tokenLabel: string
  testable: boolean
}) {
  const [cfg, setCfg] = useState<Record<string, string>>({})
  const [saved, setSaved] = useState(false)
  const [result, setResult] = useState<{ ok: boolean; text: string } | null>(null)

  useEffect(() => {
    void api.settingsGet<Record<string, string>>(id).then((v) => setCfg(v ?? {}))
  }, [id])

  const save = async () => {
    try {
      await api.settingsSet(id, cfg)
      setSaved(true)
      setTimeout(() => setSaved(false), 2000)
    } catch (e) {
      setResult({ ok: false, text: errorMessage(e) })
    }
  }
  const test = async () => {
    setResult(null)
    try {
      await api.settingsSet(id, cfg)
      setResult({ ok: true, text: await api.connectorTest(id as ConnectorKind) })
    } catch (e) {
      setResult({ ok: false, text: errorMessage(e) })
    }
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <Plug className="size-4" /> {title}
        </CardTitle>
        <CardDescription>{description}</CardDescription>
      </CardHeader>
      <CardContent className="grid gap-3">
        {fields.map((f) => (
          <div key={f.key} className="grid gap-1.5">
            <Label htmlFor={`${id}-${f.key}`}>{f.label}</Label>
            <Input id={`${id}-${f.key}`} value={cfg[f.key] ?? ''} placeholder={f.placeholder} onChange={(e) => setCfg({ ...cfg, [f.key]: e.target.value })} />
          </div>
        ))}
        <SecretField label={tokenLabel} secretKey={`connector:${id}`} />
        <div className="flex items-center gap-2">
          <Button onClick={() => void save()}>{saved ? <><Check className="size-4" /> Enregistré</> : 'Enregistrer'}</Button>
          {testable && (
            <Button variant="outline" onClick={() => void test()}>
              Tester la connexion
            </Button>
          )}
          {result && <span className={`text-sm ${result.ok ? 'text-state-success' : 'text-destructive'}`}>{result.text}</span>}
        </div>
      </CardContent>
    </Card>
  )
}

/** Dossier dans lequel les agents lisent / écrivent leurs fichiers (outils fs_*, Git). */
function WorkspaceCard() {
  const [path, setPath] = useState('')
  const [isolate, setIsolate] = useState<boolean | null>(null)
  const [saved, setSaved] = useState(false)
  useEffect(() => {
    void api.settingsGet<{ path?: string; isolate?: boolean }>('workspace').then((v) => {
      setPath(v?.path ?? '')
      setIsolate(v?.isolate ?? null)
    })
  }, [])
  // Par défaut : isolé pour le dossier de l'application, partagé pour un dossier choisi (ex. un dépôt Git).
  const effective = isolate ?? !path.trim()
  return (
    <Card>
      <CardHeader>
        <CardTitle>Dossier de travail des agents</CardTitle>
        <CardDescription>
          Les agents y lisent et écrivent des fichiers (outils fs_read, fs_write, fs_list). Si c’est un dépôt Git, les outils git_* sont aussi disponibles. Vide = dossier par défaut de l’application. Pris en compte à la prochaine exécution.
        </CardDescription>
      </CardHeader>
      <CardContent className="grid gap-3">
        <FolderInput value={path} onChange={setPath} placeholder="Vide = dossier de l’application" />
        <label className="flex items-center gap-2 text-sm">
          <Switch checked={effective} onCheckedChange={setIsolate} />
          Un sous-dossier par exécution (runs/…) : deux exécutions ne se mélangent pas
        </label>
        <div>
          <Button
            onClick={() =>
              void api.settingsSet('workspace', { path, isolate: effective }).then(() => {
                setSaved(true)
                setTimeout(() => setSaved(false), 2000)
              })
            }
          >
            {saved ? <><Check className="size-4" /> Enregistré</> : 'Enregistrer'}
          </Button>
        </div>
      </CardContent>
    </Card>
  )
}

interface Quotas {
  max_concurrent_pipelines: number
  auto_approve_skills: boolean
  /** 0 = pas de limite. */
  max_tokens_per_run?: number
  max_cost_per_run?: number
}

interface PriceRule {
  prefix: string
  input: number
  output: number
}

/** Tarifs par modèle, pour convertir les jetons consommés en coût. */
function PricingCard() {
  const [rules, setRules] = useState<PriceRule[]>([])
  const [msg, setMsg] = useState<string | null>(null)
  useEffect(() => {
    void api.settingsGet<{ rules?: PriceRule[] }>('pricing').then((v) => setRules(v?.rules ?? []))
  }, [])
  const set = (i: number, patch: Partial<PriceRule>) => setRules(rules.map((r, k) => (k === i ? { ...r, ...patch } : r)))
  return (
    <Card>
      <CardHeader>
        <CardTitle>Tarifs des modèles</CardTitle>
        <CardDescription>
          Prix en dollars par million de jetons, d’après la grille de votre fournisseur. Sans tarif, seuls les jetons sont comptés. Une règle s’applique aux modèles dont le nom commence par le préfixe (le plus long l’emporte).
        </CardDescription>
      </CardHeader>
      <CardContent className="grid gap-2">
        {rules.map((r, i) => (
          <div key={i} className="grid grid-cols-[1fr_7rem_7rem_auto] items-center gap-2">
            <Input value={r.prefix} placeholder="préfixe, ex. claude-sonnet" onChange={(e) => set(i, { prefix: e.target.value })} />
            <Input type="number" min={0} step={0.1} value={r.input} title="$ / million de jetons en entrée" onChange={(e) => set(i, { input: Number(e.target.value) })} />
            <Input type="number" min={0} step={0.1} value={r.output} title="$ / million de jetons en sortie" onChange={(e) => set(i, { output: Number(e.target.value) })} />
            <Button variant="ghost" size="sm" onClick={() => setRules(rules.filter((_, k) => k !== i))}>
              Retirer
            </Button>
          </div>
        ))}
        {rules.length > 0 && <p className="text-xs text-muted-foreground">Colonnes : préfixe du modèle · $ entrée / M · $ sortie / M</p>}
        <div className="flex items-center gap-2">
          <Button variant="outline" onClick={() => setRules([...rules, { prefix: '', input: 0, output: 0 }])}>
            Ajouter un tarif
          </Button>
          <Button
            onClick={() =>
              void api
                .settingsSet('pricing', { rules: rules.filter((r) => r.prefix.trim()) })
                .then(() => setMsg('Enregistré.'))
                .catch((e) => setMsg(errorMessage(e)))
            }
          >
            Enregistrer
          </Button>
          {msg && <span className="text-sm text-muted-foreground">{msg}</span>}
        </div>
      </CardContent>
    </Card>
  )
}

/** Affichage : thème et densité, gardés sur cette machine. */
function DisplayCard() {
  const { theme, density, setTheme, setDensity } = usePrefs()
  return (
    <Card>
      <CardHeader>
        <CardTitle>Affichage</CardTitle>
        <CardDescription>Aussi accessible par la palette de commandes (Ctrl+K). Raccourcis : Ctrl+1 à Ctrl+5 pour changer de vue.</CardDescription>
      </CardHeader>
      <CardContent className="flex flex-wrap gap-6">
        <label className="flex items-center gap-2 text-sm">
          <Switch checked={theme === 'light'} onCheckedChange={(on) => setTheme(on ? 'light' : 'dark')} />
          Thème clair
        </label>
        <label className="flex items-center gap-2 text-sm">
          <Switch checked={density === 'compact'} onCheckedChange={(on) => setDensity(on ? 'compact' : 'comfortable')} />
          Densité compacte
        </label>
      </CardContent>
    </Card>
  )
}

/** Exécution en arrière-plan : l'application reste active (zone de notification) pour que planifications et déclencheurs tournent. */
function BackgroundCard() {
  const [on, setOn] = useState(false)
  const [error, setError] = useState<string | null>(null)
  useEffect(() => {
    void api.backgroundStatus().then(setOn).catch(() => undefined)
  }, [])
  const toggle = async (v: boolean) => {
    setError(null)
    try {
      await api.backgroundSet(v)
      setOn(v)
    } catch (e) {
      setError(errorMessage(e))
    }
  }
  return (
    <Card>
      <CardHeader>
        <CardTitle>Arrière-plan</CardTitle>
        <CardDescription>
          Lance AgentForge à l’ouverture de votre session, sans fenêtre, et le garde actif dans la zone de notification même quand vous fermez la fenêtre : les planifications et les déclencheurs (webhook, Jira, JQL) continuent de se déclencher. Pour quitter vraiment : icône de la zone de notification → Quitter. L’ordinateur doit rester allumé et la session ouverte.
        </CardDescription>
      </CardHeader>
      <CardContent className="flex flex-wrap items-center gap-3">
        <label className="flex items-center gap-2 text-sm">
          <Switch checked={on} onCheckedChange={(v) => void toggle(v)} />
          Garder l’application active en arrière-plan
        </label>
        {error && <span className="text-sm text-destructive">{error}</span>}
      </CardContent>
    </Card>
  )
}

/**
 * Transcription des fichiers audio et vidéo de la base de connaissance : service compatible OpenAI
 * (`/audio/transcriptions`). Sans ce réglage, ces fichiers sont signalés comme non indexés.
 */
function TranscriptionCard() {
  const [cfg, setCfg] = useState({ base_url: '', model: 'whisper-1' })
  const [key, setKey] = useState('')
  const [hasKey, setHasKey] = useState(false)
  const [saved, setSaved] = useState(false)
  const [error, setError] = useState<string | null>(null)
  useEffect(() => {
    void api.settingsGet<{ base_url?: string; model?: string }>('transcription').then((v) => v && setCfg({ base_url: v.base_url ?? '', model: v.model ?? 'whisper-1' }))
    void api.secretExists('transcription_api_key').then(setHasKey).catch(() => undefined)
  }, [])
  const save = async () => {
    setError(null)
    try {
      await api.settingsSet('transcription', { base_url: cfg.base_url.trim(), model: cfg.model.trim() })
      if (key.trim()) {
        await api.secretSet('transcription_api_key', key.trim())
        setHasKey(true)
        setKey('')
      }
      setSaved(true)
      setTimeout(() => setSaved(false), 2000)
    } catch (e) {
      setError(errorMessage(e))
    }
  }
  const preset = (base_url: string, model: string) => setCfg({ base_url, model })
  return (
    <Card>
      <CardHeader>
        <CardTitle>Transcription audio et vidéo</CardTitle>
        <CardDescription>
          Pour indexer les voix, enregistrements et vidéos d’une base de connaissance : AgentForge envoie l’audio à un service de transcription compatible OpenAI et indexe le texte, horodaté par tranches de dix minutes. Avec ffmpeg installé, la piste audio est extraite
          et découpée (vidéos et longs fichiers) ; sans lui, seuls les fichiers de moins de 24 Mo dans un format courant (mp3, wav, m4a, mp4, webm…) passent. Le fichier est envoyé au service que vous indiquez : choisissez un service local si le contenu est confidentiel.
        </CardDescription>
      </CardHeader>
      <CardContent className="grid gap-3">
        <div className="flex flex-wrap gap-2">
          <Button size="sm" variant="outline" onClick={() => preset('https://api.openai.com/v1', 'whisper-1')}>OpenAI</Button>
          <Button size="sm" variant="outline" onClick={() => preset('https://api.groq.com/openai/v1', 'whisper-large-v3-turbo')}>Groq</Button>
          <Button size="sm" variant="outline" onClick={() => preset('http://localhost:8000/v1', 'Systran/faster-whisper-small')}>Local (faster-whisper-server)</Button>
        </div>
        <div className="grid gap-3 sm:grid-cols-2">
          <div className="grid gap-1.5">
            <Label htmlFor="tr-url">Adresse du service</Label>
            <Input id="tr-url" placeholder="https://api.openai.com/v1" value={cfg.base_url} onChange={(e) => setCfg({ ...cfg, base_url: e.target.value })} />
          </div>
          <div className="grid gap-1.5">
            <Label htmlFor="tr-model">Modèle</Label>
            <Input id="tr-model" value={cfg.model} onChange={(e) => setCfg({ ...cfg, model: e.target.value })} />
          </div>
        </div>
        <div className="grid gap-1.5">
          <Label htmlFor="tr-key">Clé d’API {hasKey && <span className="text-xs text-muted-foreground">(enregistrée — laissez vide pour la conserver)</span>}</Label>
          <Input id="tr-key" type="password" placeholder="Inutile pour un service local" value={key} onChange={(e) => setKey(e.target.value)} />
        </div>
        <div className="flex items-center gap-3">
          <Button onClick={() => void save()}>Enregistrer</Button>
          {saved && <span className="text-sm text-state-success">Enregistré</span>}
          {error && <span className="text-sm text-destructive">{error}</span>}
        </div>
      </CardContent>
    </Card>
  )
}

/** Notifications système : fin d'exécution et validation requise, quand la fenêtre n'est pas au premier plan. */
function NotificationsCard() {
  const [on, setOn] = useState(notificationsEnabled())
  const [msg, setMsg] = useState<string | null>(null)
  return (
    <Card>
      <CardHeader>
        <CardTitle>Notifications</CardTitle>
        <CardDescription>Une notification système quand une exécution se termine ou attend votre validation, si l’application n’est pas au premier plan.</CardDescription>
      </CardHeader>
      <CardContent className="flex flex-wrap items-center gap-3">
        <label className="flex items-center gap-2 text-sm">
          <Switch
            checked={on}
            onCheckedChange={(v) => {
              setNotificationsEnabled(v)
              setOn(v)
            }}
          />
          Activer les notifications
        </label>
        <Button variant="outline" size="sm" onClick={() => void notify('AgentForge', 'Les notifications fonctionnent.', true).then((ok) => setMsg(ok ? 'Notification envoyée.' : 'Non envoyée (désactivées, refusées par le système, ou hors de l’application).'))}>
          Envoyer un essai
        </Button>
        {msg && <span className="text-sm text-muted-foreground">{msg}</span>}
      </CardContent>
    </Card>
  )
}

function QuotasCard() {
  const [q, setQ] = useState<Quotas>({ max_concurrent_pipelines: 4, auto_approve_skills: false })
  const [msg, setMsg] = useState<string | null>(null)
  useEffect(() => {
    void api.settingsGet<Quotas>('quotas').then((v) => v && setQ({ ...q, ...v }))
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])
  return (
    <Card>
      <CardHeader>
        <CardTitle>Quotas et autonomie</CardTitle>
        <CardDescription>Appliqués au prochain démarrage de l’application.</CardDescription>
      </CardHeader>
      <CardContent className="grid gap-3">
        <div className="grid gap-1.5">
          <Label htmlFor="q-conc">Pipelines exécutés en parallèle</Label>
          <Input id="q-conc" type="number" min={1} max={32} value={q.max_concurrent_pipelines} onChange={(e) => setQ({ ...q, max_concurrent_pipelines: Math.max(1, Number(e.target.value)) })} />
        </div>
        <div className="grid grid-cols-2 gap-3">
          <div className="grid gap-1.5">
            <Label htmlFor="q-tok">Jetons max par exécution (0 = illimité)</Label>
            <Input id="q-tok" type="number" min={0} step={10000} value={q.max_tokens_per_run ?? 0} onChange={(e) => setQ({ ...q, max_tokens_per_run: Math.max(0, Number(e.target.value)) })} />
          </div>
          <div className="grid gap-1.5">
            <Label htmlFor="q-cost">Coût max par exécution en $ (0 = illimité)</Label>
            <Input id="q-cost" type="number" min={0} step={0.5} value={q.max_cost_per_run ?? 0} onChange={(e) => setQ({ ...q, max_cost_per_run: Math.max(0, Number(e.target.value)) })} />
          </div>
        </div>
        <p className="text-xs text-muted-foreground">Les budgets s’appliquent immédiatement : une exécution qui les dépasse s’arrête avant l’agent suivant (reprise possible).</p>
        <label className="flex items-center gap-2 text-sm">
          <Switch checked={q.auto_approve_skills} onCheckedChange={(v) => setQ({ ...q, auto_approve_skills: v })} />
          Approuver automatiquement les skills appris
        </label>
        <div className="flex items-center gap-2">
          <Button
            onClick={() =>
              void api
                .settingsSet('quotas', q)
                .then(() => setMsg('Enregistré — redémarrez pour appliquer.'))
                .catch((e) => setMsg(errorMessage(e)))
            }
          >
            Enregistrer
          </Button>
          {msg && <span className="text-sm text-muted-foreground">{msg}</span>}
        </div>
      </CardContent>
    </Card>
  )
}

export function SettingsView() {
  const team = useSession((s) => s.serverUrl !== null)
  const admin = useCan('admin')
  // Les réglages d'un espace d'équipe (clés, connecteurs, accès) appartiennent à ses administrateurs.
  if (!admin)
    return (
      <div className="h-full overflow-y-auto p-5">
        <div className="mx-auto grid max-w-3xl gap-5">
          <TeamCard />
          <p data-testid="settings-admin-only" className="text-sm text-muted-foreground">
            Les autres réglages de l’espace (clés des fournisseurs, connecteurs, accès) sont gérés par ses administrateurs.
          </p>
        </div>
      </div>
    )
  return (
    <div className="h-full overflow-y-auto p-5">
      <div className="mx-auto grid max-w-3xl gap-5">
        <TeamCard />
        <Card>
          <CardHeader>
            <CardTitle>Fournisseurs LLM</CardTitle>
            <CardDescription>
              {team
                ? 'Les clés sont chiffrées sur le serveur et servent à toute l’équipe. Elles ne sont jamais réaffichées : on ne peut que les remplacer.'
                : 'Les clés sont conservées dans le trousseau du système. Ollama (local) ne requiert aucune clé.'}
            </CardDescription>
          </CardHeader>
          <CardContent className="grid gap-4">
            <div className="grid gap-2">
              <SecretField label="Clé API OpenAI" secretKey="llm:openai" placeholder="sk-…" />
              <LlmTest provider="openai" />
            </div>
            <div className="grid gap-2">
              <SecretField label="Clé API Anthropic" secretKey="llm:anthropic" placeholder="sk-ant-…" />
              <LlmTest provider="anthropic" />
            </div>
            <div className="grid gap-2">
              <SecretField label="Clé API Google Gemini" secretKey="llm:gemini" placeholder="AIza…" />
              <LlmTest provider="gemini" />
            </div>
            {!team && <div className="grid gap-2">
              <Label>Claude Code (abonnement Max / Pro)</Label>
              <p className="text-xs text-muted-foreground">
                Utilise le CLI <code>claude</code> installé sur cette machine, donc votre abonnement au lieu du crédit API. Connectez-le d’abord (<code>claude</code> puis <code>/login</code>). Modèles : <code>claude-sonnet-5-5</code>, <code>claude-opus-5-5</code>…
                Les outils de la plateforme restent disponibles (appelés via le texte) ; c’est plus lent qu’une API directe et soumis aux limites de votre abonnement.
              </p>
              <LlmTest provider="claude_code" />
            </div>}
            <div className="grid gap-2">
              <Label>{team ? 'Ollama (sur le serveur, http://localhost:11434)' : 'Ollama (local, http://localhost:11434)'}</Label>
              <LlmTest provider="ollama" />
            </div>
          </CardContent>
        </Card>

        <ConnectionsCard />

        <ConnectorCard
          id="jira"
          title="Jira"
          description="Source des tickets à traiter par les pipelines."
          fields={[
            { key: 'base_url', label: 'URL', placeholder: 'https://monentreprise.atlassian.net' },
            { key: 'email', label: 'E-mail du compte' },
            { key: 'jql', label: 'Requête JQL de déclenchement', placeholder: 'project = PROJ AND status = "À faire"' },
          ]}
          tokenLabel="Jeton API Jira"
          testable
        />
        <ConnectorCard
          id="gitlab"
          title="GitLab"
          description="Dépôt et merge requests."
          fields={[
            { key: 'base_url', label: 'URL', placeholder: 'https://gitlab.com' },
            { key: 'project', label: 'Projet (id ou chemin)', placeholder: 'groupe/projet' },
          ]}
          tokenLabel="Jeton d’accès GitLab"
          testable
        />
        <ConnectorCard
          id="github"
          title="GitHub"
          description="Alternative à GitLab pour les pull requests. Le « propriétaire » est le compte ou l’organisation qui possède le dépôt : c’est la première partie de son adresse. Pour github.com/acme/site, saisissez acme/site."
          fields={[{ key: 'repo', label: 'Dépôt (propriétaire/nom)', placeholder: 'acme/site' }]}
          tokenLabel="Jeton GitHub (jeton d’accès personnel, droit « Pull requests » en écriture)"
          testable
        />
        <ConnectorCard
          id="confluence"
          title="Confluence"
          description="Documentation indexée comme base de connaissance."
          fields={[
            { key: 'base_url', label: 'URL', placeholder: 'https://monentreprise.atlassian.net/wiki' },
            { key: 'email', label: 'E-mail du compte' },
          ]}
          tokenLabel="Jeton API Confluence"
          testable
        />
        <WorkspaceCard />
        <TelemetryCard />
        <WebCard />
        <SandboxCard />
        <McpCard />
        <PricingCard />
        <QuotasCard />
        <FilesCard />
        <BackupCard />
        <DisplayCard />
        <NotificationsCard />
        <TranscriptionCard />
        {!team && <BackgroundCard />}
      </div>
    </div>
  )
}
