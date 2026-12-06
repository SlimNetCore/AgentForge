import { useCallback, useEffect, useState } from 'react'

import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import { Textarea } from '@/components/ui/textarea'
import { api, errorMessage } from '@/lib/api'

interface Telemetry {
  enabled: boolean
  endpoint: string
  service_name: string
  include_content: boolean
}

interface Status {
  at: string
  ok: boolean
  message: string
}

const NONE: Telemetry = { enabled: false, endpoint: '', service_name: 'agentforge', include_content: false }
/** En-têtes d'authentification du collecteur, gardés dans le trousseau du système. */
const HEADERS_KEY = 'telemetry:headers'

/** Observabilité : envoi de chaque exécution terminée, comme trace OpenTelemetry, vers un collecteur. */
export function TelemetryCard() {
  const [cfg, setCfg] = useState<Telemetry>(NONE)
  const [saved, setSaved] = useState<Telemetry>(NONE)
  const [headers, setHeaders] = useState('')
  const [hasHeaders, setHasHeaders] = useState(false)
  const [status, setStatus] = useState<Status | null>(null)
  const [msg, setMsg] = useState<{ ok: boolean; text: string } | null>(null)
  const [busy, setBusy] = useState(false)

  const refresh = useCallback(() => {
    void api.secretExists(HEADERS_KEY).then(setHasHeaders).catch(() => setHasHeaders(false))
    void api.settingsGet<Status>('telemetry_status').then(setStatus).catch(() => setStatus(null))
  }, [])
  useEffect(() => {
    void api.settingsGet<Partial<Telemetry>>('telemetry').then((v) => {
      const next = { ...NONE, ...(v ?? {}) }
      setCfg(next)
      setSaved(next)
    })
    refresh()
  }, [refresh])

  const dirty = JSON.stringify(cfg) !== JSON.stringify(saved) || headers.trim() !== ''
  const save = async () => {
    await api.settingsSet('telemetry', { ...cfg, endpoint: cfg.endpoint.trim(), service_name: cfg.service_name.trim() || 'agentforge' })
    if (headers.trim()) {
      await api.secretSet(HEADERS_KEY, headers.trim())
      setHeaders('')
    }
    setSaved(cfg)
    refresh()
  }
  const run = (fn: () => Promise<string>) => {
    setBusy(true)
    setMsg(null)
    fn()
      .then((text) => setMsg({ ok: true, text }))
      .catch((e) => setMsg({ ok: false, text: errorMessage(e) }))
      .finally(() => {
        setBusy(false)
        refresh()
      })
  }

  return (
    <Card data-testid="telemetry-card">
      <CardHeader>
        <CardTitle>Observabilité (OpenTelemetry)</CardTitle>
        <CardDescription>
          Envoie chaque exécution terminée comme une trace à votre outil de supervision (Jaeger, Grafana Tempo, Honeycomb, Datadog, Langfuse…) : un span par passage d’agent et par appel d’outil, avec durées, erreurs, jetons et coût. Protocole OTLP
          sur HTTP.
        </CardDescription>
      </CardHeader>
      <CardContent className="grid gap-3">
        <label className="flex items-center gap-2 text-sm">
          <Switch checked={cfg.enabled} onCheckedChange={(enabled) => setCfg({ ...cfg, enabled })} />
          Exporter les exécutions
        </label>
        <div className="grid gap-3 sm:grid-cols-[1fr_220px]">
          <div className="grid gap-1.5">
            <Label htmlFor="otel-endpoint">Adresse du collecteur</Label>
            <Input id="otel-endpoint" className="font-mono text-xs" placeholder="http://localhost:4318" value={cfg.endpoint} onChange={(e) => setCfg({ ...cfg, endpoint: e.target.value })} />
          </div>
          <div className="grid gap-1.5">
            <Label htmlFor="otel-service">Nom du service</Label>
            <Input id="otel-service" className="text-xs" value={cfg.service_name} onChange={(e) => setCfg({ ...cfg, service_name: e.target.value })} />
          </div>
        </div>
        <p className="text-xs text-muted-foreground">
          <code>/v1/traces</code> est ajouté s’il manque. Le port habituel d’un collecteur OTLP sur HTTP est 4318.
        </p>
        <div className="grid gap-1.5">
          <Label htmlFor="otel-headers">En-têtes d’authentification (un par ligne, « Nom: valeur »)</Label>
          <Textarea
            id="otel-headers"
            rows={2}
            className="font-mono text-xs"
            autoComplete="off"
            placeholder={hasHeaders ? 'Des en-têtes sont enregistrés — saisir pour les remplacer' : 'x-honeycomb-team: …\nAuthorization: Basic …'}
            value={headers}
            onChange={(e) => setHeaders(e.target.value)}
          />
          <div className="flex items-center gap-2 text-xs text-muted-foreground">
            Gardés dans le trousseau du système, jamais dans la base.
            {hasHeaders && (
              <button type="button" className="underline hover:text-foreground" onClick={() => void api.secretDelete(HEADERS_KEY).then(refresh)}>
                Retirer les en-têtes enregistrés
              </button>
            )}
          </div>
        </div>
        <label className="flex items-start gap-2 text-sm">
          <Switch checked={cfg.include_content} onCheckedChange={(include_content) => setCfg({ ...cfg, include_content })} />
          <span>
            Joindre le contenu (consignes, résultats, arguments des outils)
            <span className="block text-xs text-muted-foreground">Désactivé, seuls les noms, durées, statuts, jetons et coûts quittent cette machine. Activé, le texte traité par vos agents est envoyé au collecteur.</span>
          </span>
        </label>
        <div className="flex flex-wrap items-center gap-2">
          <Button disabled={!dirty || busy} onClick={() => run(async () => (await save(), 'Réglages enregistrés : ils s’appliquent à la prochaine exécution.'))}>
            Enregistrer
          </Button>
          <Button variant="outline" disabled={busy || dirty || !cfg.enabled || !cfg.endpoint.trim()} title={dirty ? 'Enregistrez d’abord' : undefined} onClick={() => run(() => api.telemetryTest())}>
            {busy ? 'Envoi…' : 'Envoyer une trace d’essai'}
          </Button>
        </div>
        {msg && <p className={`text-sm ${msg.ok ? 'text-state-success' : 'text-destructive'}`}>{msg.text}</p>}
        {status && (
          <p className="text-xs text-muted-foreground" data-testid="telemetry-status">
            Dernier envoi ({new Date(status.at).toLocaleString('fr-FR')}) : <span className={status.ok ? 'text-state-success' : 'text-state-error'}>{status.ok ? 'accepté' : 'refusé'}</span> — {status.message}
          </p>
        )}
      </CardContent>
    </Card>
  )
}
