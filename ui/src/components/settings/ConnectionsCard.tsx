import { FileText, Folder, GitBranch, Ticket, Trash2 } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'

import { FolderInput } from '@/components/FolderInput'
import { SimpleSelect } from '@/components/SimpleSelect'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import { api, errorMessage } from '@/lib/api'

export type ConnectionKind = 'local_folder' | 'file' | 'github' | 'gitlab' | 'jira'

export interface Connection {
  id: string
  name: string
  kind: ConnectionKind
  path?: string
  read_only?: boolean
  repo?: string
  base_url?: string
  project?: string
  email?: string
}

export const CONNECTION_KINDS: { value: ConnectionKind; label: string; icon: typeof Folder; needsToken: boolean }[] = [
  { value: 'local_folder', label: 'Dossier local', icon: Folder, needsToken: false },
  { value: 'file', label: 'Fichier (lecture seule)', icon: FileText, needsToken: false },
  { value: 'github', label: 'Dépôt GitHub', icon: GitBranch, needsToken: true },
  { value: 'gitlab', label: 'Projet GitLab', icon: GitBranch, needsToken: true },
  { value: 'jira', label: 'Jira', icon: Ticket, needsToken: true },
]

export const loadConnections = async (): Promise<Connection[]> => (await api.settingsGet<{ items?: Connection[] }>('connections'))?.items ?? []

/** Ce que la connexion donne à un agent, en une phrase. */
export function connectionSummary(c: Connection): string {
  switch (c.kind) {
    case 'local_folder':
      return c.read_only ? `Consulte ${c.path || '…'} (lecture seule)` : `Travaille dans ${c.path || '…'} (lecture, écriture, Git si c’est un dépôt)`
    case 'file':
      return `Lit le fichier ${c.path || '…'}`
    case 'github':
      return `Dépôt GitHub ${c.repo || '…'} : lecture des fichiers, pull requests`
    case 'gitlab':
      return `Projet GitLab ${c.project || '…'} : lecture des fichiers, merge requests`
    case 'jira':
      return `Tickets Jira de ${c.base_url || '…'}`
  }
}

function TokenField({ id }: { id: string }) {
  const key = `connector:conn:${id}`
  const [exists, setExists] = useState(false)
  const [value, setValue] = useState('')
  const [error, setError] = useState<string | null>(null)
  const refresh = useCallback(() => void api.secretExists(key).then(setExists), [key])
  useEffect(refresh, [refresh])
  return (
    <div className="flex flex-wrap items-center gap-2">
      <Input type="password" className="max-w-xs" value={value} placeholder={exists ? 'Jeton enregistré — saisir pour remplacer' : 'Jeton d’accès'} onChange={(e) => setValue(e.target.value)} />
      <Button
        size="sm"
        variant="outline"
        disabled={!value.trim()}
        onClick={() =>
          void api
            .secretSet(key, value)
            .then(() => {
              setValue('')
              setError(null)
              refresh()
            })
            .catch((e) => setError(errorMessage(e)))
        }
      >
        Enregistrer le jeton
      </Button>
      <span className={`text-xs ${exists ? 'text-state-success' : 'text-muted-foreground'}`}>{exists ? 'Jeton dans le trousseau' : 'Aucun jeton'}</span>
      {error && <span className="text-xs text-destructive">{error}</span>}
    </div>
  )
}

/** Connexions nommées : chaque agent choisit ensuite les siennes dans son éditeur. */
export function ConnectionsCard() {
  const [items, setItems] = useState<Connection[]>([])
  const [results, setResults] = useState<Record<string, { ok: boolean; text: string }>>({})
  const [msg, setMsg] = useState<string | null>(null)
  useEffect(() => {
    void loadConnections().then(setItems)
  }, [])

  const set = (i: number, patch: Partial<Connection>) => setItems((xs) => xs.map((c, k) => (k === i ? { ...c, ...patch } : c)))
  const persist = async (next: Connection[]) => {
    await api.settingsSet('connections', { items: next.filter((c) => c.name.trim()) })
  }
  const save = () =>
    persist(items)
      .then(() => setMsg('Enregistré — attribuez ces connexions aux agents dans leur éditeur.'))
      .catch((e) => setMsg(errorMessage(e)))

  const test = async (c: Connection) => {
    setResults((r) => ({ ...r, [c.id]: { ok: true, text: 'Test…' } }))
    try {
      // Le test lit la connexion telle qu'affichée : pas besoin d'enregistrer avant.
      const text = await api.connectionTest(c)
      setResults((r) => ({ ...r, [c.id]: { ok: true, text } }))
    } catch (e) {
      setResults((r) => ({ ...r, [c.id]: { ok: false, text: errorMessage(e) } }))
    }
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle>Connexions des agents</CardTitle>
        <CardDescription>
          Définissez ici les accès possibles (un dossier, un fichier, un dépôt GitHub ou GitLab, un Jira), chacun avec son propre jeton. Chaque agent choisit ensuite les siens : un agent peut travailler sur GitHub pendant qu’un autre écrit en local et qu’un
          troisième ne fait que lire un fichier. Un agent sans connexion utilise les connecteurs globaux ci-dessous.
        </CardDescription>
      </CardHeader>
      <CardContent className="grid gap-3">
        {items.map((c, i) => {
          const kind = CONNECTION_KINDS.find((k) => k.value === c.kind) ?? CONNECTION_KINDS[0]
          const Icon = kind.icon
          const res = results[c.id]
          return (
            <div key={c.id} className="grid gap-2 rounded-md border p-3">
              <div className="grid gap-2 sm:grid-cols-[auto_1fr_14rem_auto] sm:items-center">
                <Icon className="size-4 text-muted-foreground" />
                <Input value={c.name} placeholder="Nom (ex. Dépôt du site, Cahier des charges)" onChange={(e) => set(i, { name: e.target.value })} />
                <SimpleSelect<ConnectionKind> value={c.kind} onChange={(k) => set(i, { kind: k })} options={CONNECTION_KINDS} />
                <Button variant="ghost" size="icon" title="Supprimer" onClick={() => setItems(items.filter((_, k) => k !== i))}>
                  <Trash2 className="size-4" />
                </Button>
              </div>

              {c.kind === 'local_folder' && (
                <>
                  <FolderInput value={c.path ?? ''} onChange={(path) => set(i, { path })} placeholder="Dossier" />
                  <label className="flex items-center gap-2 text-sm">
                    <Switch checked={!!c.read_only} onCheckedChange={(read_only) => set(i, { read_only })} />
                    Lecture seule (sinon l’agent y écrit : c’est son dossier de travail)
                  </label>
                </>
              )}
              {c.kind === 'file' && <Input value={c.path ?? ''} placeholder="Chemin complet du fichier (texte ou PDF)" onChange={(e) => set(i, { path: e.target.value })} />}
              {c.kind === 'github' && <Input value={c.repo ?? ''} placeholder="propriétaire/dépôt" onChange={(e) => set(i, { repo: e.target.value })} />}
              {c.kind === 'gitlab' && (
                <div className="grid gap-2 sm:grid-cols-2">
                  <Input value={c.base_url ?? ''} placeholder="https://gitlab.com" onChange={(e) => set(i, { base_url: e.target.value })} />
                  <Input value={c.project ?? ''} placeholder="groupe/projet" onChange={(e) => set(i, { project: e.target.value })} />
                </div>
              )}
              {c.kind === 'jira' && (
                <div className="grid gap-2 sm:grid-cols-2">
                  <Input value={c.base_url ?? ''} placeholder="https://monentreprise.atlassian.net" onChange={(e) => set(i, { base_url: e.target.value })} />
                  <Input value={c.email ?? ''} placeholder="E-mail du compte" onChange={(e) => set(i, { email: e.target.value })} />
                </div>
              )}
              {kind.needsToken && <TokenField id={c.id} />}

              <div className="flex flex-wrap items-center gap-2">
                <Button size="sm" variant="outline" onClick={() => void test(c)}>
                  Tester
                </Button>
                {res ? <span className={`text-xs ${res.ok ? 'text-state-success' : 'text-destructive'}`}>{res.text}</span> : <span className="text-xs text-muted-foreground">{connectionSummary(c)}</span>}
              </div>
            </div>
          )
        })}
        <div className="flex flex-wrap items-center gap-2">
          <Button variant="outline" onClick={() => setItems([...items, { id: crypto.randomUUID(), name: '', kind: 'local_folder' }])}>
            Ajouter une connexion
          </Button>
          <Button onClick={() => void save()}>Enregistrer</Button>
          {msg && <span className="text-sm text-muted-foreground">{msg}</span>}
        </div>
      </CardContent>
    </Card>
  )
}
