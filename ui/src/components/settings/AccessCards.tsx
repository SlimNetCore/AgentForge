import { useCallback, useEffect, useState } from 'react'

import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import { api, errorMessage } from '@/lib/api'

const BRAVE_KEY = 'connector:brave'

/** Accès web des agents : lecture de pages publiques, et recherche avec une clé Brave Search. */
export function WebCard() {
  const [enabled, setEnabled] = useState(false)
  const [hasKey, setHasKey] = useState(false)
  const [key, setKey] = useState('')
  const [msg, setMsg] = useState<string | null>(null)

  const refresh = useCallback(() => void api.secretExists(BRAVE_KEY).then(setHasKey), [])
  useEffect(() => {
    void api.settingsGet<{ enabled?: boolean }>('web').then((v) => setEnabled(!!v?.enabled))
    refresh()
  }, [refresh])

  const toggle = (on: boolean) => {
    setEnabled(on)
    api
      .settingsSet('web', { enabled: on })
      .then(() => setMsg(on ? 'Accès web activé pour les prochaines exécutions.' : 'Accès web désactivé.'))
      .catch((e) => setMsg(errorMessage(e)))
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle>Accès web des agents</CardTitle>
        <CardDescription>
          Ajoute l’outil <code>web_fetch</code> (lire une page publique) et, avec une clé Brave Search, <code>web_search</code>. Les adresses locales ou privées sont toujours refusées. Limitez ces outils agent par agent dans « Outils autorisés ».
        </CardDescription>
      </CardHeader>
      <CardContent className="grid gap-3">
        <label className="flex items-center gap-2 text-sm">
          <Switch checked={enabled} onCheckedChange={toggle} />
          Autoriser les agents à lire des pages web
        </label>
        <div className="grid gap-1.5">
          <Label htmlFor="brave-key">Clé Brave Search (pour la recherche)</Label>
          <div className="flex flex-wrap items-center gap-2">
            <Input id="brave-key" type="password" className="max-w-sm" value={key} placeholder={hasKey ? 'Clé enregistrée — saisir pour remplacer' : 'Clé d’API'} onChange={(e) => setKey(e.target.value)} />
            <Button
              variant="outline"
              disabled={!key.trim()}
              onClick={() =>
                void api
                  .secretSet(BRAVE_KEY, key)
                  .then(() => {
                    setKey('')
                    refresh()
                    setMsg('Clé enregistrée dans le trousseau.')
                  })
                  .catch((e) => setMsg(errorMessage(e)))
              }
            >
              Enregistrer
            </Button>
            <span className={`text-xs ${hasKey ? 'text-state-success' : 'text-muted-foreground'}`}>{hasKey ? 'Recherche disponible' : 'Sans clé : lecture de pages uniquement'}</span>
          </div>
        </div>
        {msg && <p className="text-sm text-muted-foreground">{msg}</p>}
      </CardContent>
    </Card>
  )
}

/** Exécution de tests par les agents dans un conteneur Docker isolé (sans réseau). */
export function SandboxCard() {
  const [enabled, setEnabled] = useState(false)
  const [image, setImage] = useState('')
  const [msg, setMsg] = useState<{ ok: boolean; text: string } | null>(null)
  useEffect(() => {
    void api.settingsGet<{ enabled?: boolean; image?: string }>('sandbox').then((v) => {
      setEnabled(!!v?.enabled)
      setImage(v?.image ?? '')
    })
  }, [])
  const save = (next: { enabled: boolean; image: string }) =>
    api
      .settingsSet('sandbox', next)
      .then(() => setMsg({ ok: true, text: 'Enregistré — pris en compte à la prochaine exécution.' }))
      .catch((e) => setMsg({ ok: false, text: errorMessage(e) }))

  return (
    <Card>
      <CardHeader>
        <CardTitle>Exécution de tests (Docker)</CardTitle>
        <CardDescription>
          Ajoute l’outil <code>run_tests</code> : l’agent lance une commande de test ou de build dans un conteneur éphémère, sans réseau, limité à son dossier de travail. Docker doit être installé et démarré.
        </CardDescription>
      </CardHeader>
      <CardContent className="grid gap-3">
        <label className="flex items-center gap-2 text-sm">
          <Switch
            checked={enabled}
            onCheckedChange={(on) => {
              setEnabled(on)
              void save({ enabled: on, image })
            }}
          />
          Autoriser les agents à exécuter des tests
        </label>
        <div className="grid gap-1.5">
          <Label htmlFor="sandbox-image">Image Docker utilisée</Label>
          <Input id="sandbox-image" value={image} placeholder="ubuntu:24.04 (ex. rust:1, node:22, python:3.12)" onChange={(e) => setImage(e.target.value)} onBlur={() => void save({ enabled, image: image.trim() })} />
          <p className="text-xs text-muted-foreground">Le conteneur n’a pas de réseau : l’image doit déjà contenir les outils et dépendances nécessaires.</p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button
            variant="outline"
            size="sm"
            onClick={() => {
              setMsg({ ok: true, text: 'Test de Docker…' })
              api
                .sandboxStatus()
                .then((text) => setMsg({ ok: true, text }))
                .catch((e) => setMsg({ ok: false, text: errorMessage(e) }))
            }}
          >
            Tester Docker
          </Button>
          {msg && <span className={`text-sm ${msg.ok ? 'text-muted-foreground' : 'text-destructive'}`}>{msg.text}</span>}
        </div>
      </CardContent>
    </Card>
  )
}
