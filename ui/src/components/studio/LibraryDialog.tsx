import { Download, Library, RefreshCw, Upload } from 'lucide-react'
import { useEffect, useMemo, useState } from 'react'

import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { api, errorMessage, type LibraryState } from '@/lib/api'
import type { ImportReport, Pipeline } from '@/lib/types'
import { useAppStore } from '@/stores/app'

/** Jeton d'accès propre à la bibliothèque, conservé dans le trousseau du système. */
const TOKEN_KEY = 'library_token'

/** Bibliothèque partagée : un dépôt Git de pipelines que l'équipe met en commun (installer, publier). */
export function LibraryDialog({ pipelines, current }: { pipelines: Pipeline[]; current: string | null }) {
  const { refreshAgents, refreshPipelines } = useAppStore()
  const [open, setOpen] = useState(false)
  const [lib, setLib] = useState<LibraryState | null>(null)
  const [url, setUrl] = useState('')
  const [token, setToken] = useState('')
  const [hasToken, setHasToken] = useState(false)
  const [filter, setFilter] = useState('')
  const [busy, setBusy] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [report, setReport] = useState<ImportReport | null>(null)
  const [publishId, setPublishId] = useState('')
  const [message, setMessage] = useState('')
  const [published, setPublished] = useState<string | null>(null)

  useEffect(() => {
    if (!open) return
    setPublishId((p) => p || current || pipelines[0]?.id || '')
    void api
      .libraryGet()
      .then((l) => {
        setLib(l)
        setUrl((u) => u || l.url)
      })
      .catch((e) => setError(errorMessage(e)))
    void api.secretExists(TOKEN_KEY).then(setHasToken).catch(() => setHasToken(false))
  }, [open, current, pipelines])

  const act = async (label: string, fn: () => Promise<void>) => {
    setBusy(label)
    setError(null)
    setReport(null)
    setPublished(null)
    try {
      await fn()
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setBusy(null)
    }
  }

  const sync = () =>
    act('sync', async () => {
      if (token.trim()) {
        await api.secretSet(TOKEN_KEY, token.trim())
        setToken('')
        setHasToken(true)
      }
      setLib(await api.librarySync(url))
    })

  const install = (file: string) =>
    act(file, async () => {
      setReport(await api.libraryInstall(file))
      await Promise.all([refreshAgents(), refreshPipelines()])
      setLib(await api.libraryGet())
    })

  const publish = () =>
    act('publish', async () => {
      setPublished(await api.libraryPublish(publishId, message))
      setMessage('')
      setLib(await api.libraryGet())
    })

  const shown = useMemo(() => {
    const q = filter.trim().toLowerCase()
    return (lib?.items ?? []).filter((i) => !q || `${i.pipelines.join(' ')} ${i.description} ${i.path}`.toLowerCase().includes(q))
  }, [lib, filter])

  return (
    <>
      <Button variant="outline" size="sm" onClick={() => setOpen(true)} data-testid="library-open">
        <Library className="size-3.5" /> Bibliothèque
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="flex max-h-[90vh] w-[95vw] flex-col gap-3 overflow-hidden sm:max-w-3xl">
          <DialogHeader>
            <DialogTitle>Bibliothèque partagée</DialogTitle>
            <DialogDescription>
              Un dépôt Git que votre équipe met en commun : chaque fichier <code>.agentforge.json</code> qu’il contient est un pipeline prêt à installer, avec ses agents, ses skills et ses réglages. Les clés API et les jetons ne quittent jamais
              cette machine.
            </DialogDescription>
          </DialogHeader>

          <div className="grid gap-2 rounded-md border p-3">
            <div className="grid gap-1.5">
              <Label htmlFor="library-url">Adresse du dépôt</Label>
              <div className="flex gap-2">
                <Input id="library-url" className="font-mono text-xs" placeholder="https://github.com/equipe/pipelines.git" value={url} onChange={(e) => setUrl(e.target.value)} />
                <Button disabled={busy !== null || !url.trim()} onClick={() => void sync()}>
                  <RefreshCw className={busy === 'sync' ? 'size-4 animate-spin' : 'size-4'} /> {busy === 'sync' ? 'Synchronisation…' : 'Synchroniser'}
                </Button>
              </div>
            </div>
            <div className="grid gap-1.5">
              <Label htmlFor="library-token">Jeton d’accès (dépôt privé, ou pour publier)</Label>
              <div className="flex gap-2">
                <Input id="library-token" type="password" autoComplete="off" className="text-xs" placeholder={hasToken ? 'Un jeton est enregistré — saisir pour le remplacer' : 'Facultatif pour un dépôt public en lecture'} value={token} onChange={(e) => setToken(e.target.value)} />
                {hasToken && (
                  <Button
                    variant="outline"
                    onClick={() =>
                      void act('token', async () => {
                        await api.secretDelete(TOKEN_KEY)
                        setHasToken(false)
                      })
                    }
                  >
                    Retirer
                  </Button>
                )}
              </div>
              <p className="text-xs text-muted-foreground">
                Enregistré dans le trousseau du système à la prochaine synchronisation. Sans jeton ici, celui du connecteur GitHub ou GitLab est utilisé.
                {lib?.synced_at && ` Dernière synchronisation : ${new Date(lib.synced_at).toLocaleString('fr-FR')}.`}
              </p>
            </div>
          </div>

          {lib && lib.url && (
            <>
              <div className="flex items-center gap-2">
                <Input className="h-8 w-64 text-xs" placeholder="Rechercher un pipeline" aria-label="Rechercher dans la bibliothèque" value={filter} onChange={(e) => setFilter(e.target.value)} />
                <span className="text-xs text-muted-foreground">
                  {lib.items.length} pipeline{lib.items.length > 1 ? 's' : ''} disponible{lib.items.length > 1 ? 's' : ''}
                </span>
              </div>
              <ul className="grid min-h-0 flex-1 gap-2 overflow-y-auto" data-testid="library-list">
                {lib.items.length === 0 && <li className="text-sm text-muted-foreground">Le dépôt ne contient encore aucun paquet. Publiez-y un pipeline ci-dessous.</li>}
                {shown.map((i) => (
                  <li key={i.file} className="flex items-start gap-3 rounded-md border p-2.5">
                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-2 text-sm font-medium">
                        {i.pipelines.join(', ') || 'Sans nom'}
                        {i.installed && <span className="rounded bg-state-success/15 px-1.5 py-0.5 text-[10px] font-normal text-state-success">déjà présent</span>}
                      </div>
                      {i.description && <p className="text-xs text-muted-foreground">{i.description}</p>}
                      <p className="mt-0.5 text-[11px] text-muted-foreground">
                        {i.agents} agent{i.agents > 1 ? 's' : ''} · {i.skills} skill{i.skills > 1 ? 's' : ''} · <span className="font-mono">{i.path}</span> · {i.exported_at.slice(0, 10)}
                      </p>
                    </div>
                    <Button size="sm" variant={i.installed ? 'outline' : 'default'} disabled={busy !== null} onClick={() => void install(i.file)} title={i.installed ? 'Installe une copie : l’existant n’est pas modifié' : undefined}>
                      <Download className="size-3.5" /> {busy === i.file ? 'Installation…' : i.installed ? 'Installer une copie' : 'Installer'}
                    </Button>
                  </li>
                ))}
              </ul>

              <div className="grid gap-2 rounded-md border p-3">
                <Label htmlFor="library-publish">Publier un pipeline dans la bibliothèque</Label>
                <div className="flex flex-wrap gap-2">
                  <select id="library-publish" className="h-9 rounded-md border bg-background px-2 text-sm" value={publishId} onChange={(e) => setPublishId(e.target.value)}>
                    {pipelines.map((p) => (
                      <option key={p.id} value={p.id}>
                        {p.name}
                      </option>
                    ))}
                  </select>
                  <Input className="min-w-40 flex-1 text-xs" placeholder="Message (facultatif) : ce qui change" aria-label="Message de publication" value={message} onChange={(e) => setMessage(e.target.value)} />
                  <Button variant="outline" disabled={busy !== null || !publishId} onClick={() => void publish()}>
                    <Upload className="size-4" /> {busy === 'publish' ? 'Publication…' : 'Publier'}
                  </Button>
                </div>
                <p className="text-xs text-muted-foreground">
                  Envoie le pipeline dans le dépôt (commit et push), en remplaçant sa version précédente. Les mémoires, les connexions et les réglages de cette machine ne sont pas publiés. Attention : les instructions des agents et les en-têtes des
                  nœuds HTTP le sont — n’y laissez aucun secret.
                </p>
              </div>
            </>
          )}

          {error && <p className="text-sm text-destructive">{error}</p>}
          {published && <p className="text-sm text-state-success">Publié dans la bibliothèque : {published}</p>}
          {report && (
            <p className="text-sm text-state-success" data-testid="library-report">
              Installé : {report.pipelines_created.join(', ') || '—'} ({report.agents_created.length} agent{report.agents_created.length > 1 ? 's' : ''} créé{report.agents_created.length > 1 ? 's' : ''}
              {report.agents_reused.length > 0 && `, ${report.agents_reused.length} réutilisé(s)`}).{report.warnings.length > 0 && ` ${report.warnings.join(' ')}`}
            </p>
          )}
        </DialogContent>
      </Dialog>
    </>
  )
}
