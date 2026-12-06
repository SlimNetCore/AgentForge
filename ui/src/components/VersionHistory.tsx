import { History, Pencil, RotateCcw } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'

import { DiffView } from '@/components/DiffView'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { api, errorMessage, type VersionRuns } from '@/lib/api'
import { latestByVersion, type EvalRun } from '@/lib/evalRuns'
import type { Agent, Version } from '@/lib/types'
import { cn } from '@/lib/utils'

/** Texte comparable d'une configuration d'agent (ce qui influence son comportement). */
export function agentAsText(a: Pick<Agent, 'name' | 'role' | 'provider' | 'model' | 'temperature' | 'max_iterations' | 'system_prompt'>): string {
  return `Nom : ${a.name}\nRôle : ${a.role}\nModèle : ${a.provider} / ${a.model}\nTempérature : ${a.temperature}\nItérations max : ${a.max_iterations}\n\n${a.system_prompt}`
}

interface Props {
  entityType: 'agent' | 'skill' | 'pipeline'
  entityId: string
  /** Version actuelle, sous forme de texte comparable. */
  currentText: string
  /** Convertit le contenu enregistré d'une version en texte comparable. */
  toText: (content: string) => string
  onRestored: () => void
  /** Pour les pipelines : enregistre l'état actuel comme version nommée. */
  onSnapshot?: (label: string) => Promise<void>
  /** Pour les pipelines : contenu de l'état actuel (au format d'une version), relu à l'ouverture. */
  loadCurrent?: () => Promise<string>
}

const CURRENT = 'current'

/** Nom court d'une version : « v12 » ou « v12 · stable ». */
export const versionName = (v: Pick<Version, 'number' | 'label'>) => `${v.number > 0 ? `v${v.number}` : 'version'}${v.label ? ` · ${v.label}` : ''}`

/** Bouton « Historique » : liste des versions, comparaison (avec l'état actuel ou une autre version), restauration. */
export function VersionHistory({ entityType, entityId, currentText, toText, onRestored, onSnapshot, loadCurrent }: Props) {
  const [open, setOpen] = useState(false)
  const [versions, setVersions] = useState<Version[]>([])
  const [runs, setRuns] = useState<Record<string, VersionRuns>>({})
  const [selected, setSelected] = useState<string | null>(null)
  const [evals, setEvals] = useState<Record<string, EvalRun>>({})
  const [against, setAgainst] = useState<string>(CURRENT)
  const [currentContent, setCurrentContent] = useState<string | null>(null)
  const [label, setLabel] = useState('')
  const [renaming, setRenaming] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const isPipeline = entityType === 'pipeline'

  const load = useCallback(async () => {
    const v = await api.versionsList(entityType, entityId)
    setVersions(v)
    setSelected((s) => (s && v.some((x) => x.id === s) ? s : (v[0]?.id ?? null)))
    if (isPipeline) {
      const r = await api.versionRuns(entityId).catch(() => [])
      setRuns(Object.fromEntries(r.map((x) => [x.version_id, x])))
      const ev = await api.settingsGet<{ runs?: EvalRun[] }>(`eval_runs:${entityId}`).catch(() => null)
      setEvals(latestByVersion(ev?.runs ?? []))
    }
    if (loadCurrent) setCurrentContent(await loadCurrent())
  }, [entityType, entityId, isPipeline, loadCurrent])
  useEffect(() => {
    if (open) void load().catch((e) => setError(errorMessage(e)))
  }, [open, load])

  const current = versions.find((v) => v.id === selected)
  const other = against === CURRENT ? undefined : versions.find((v) => v.id === against)
  const safeText = (content: string) => {
    try {
      return toText(content)
    } catch {
      return content
    }
  }
  const nowText = currentContent !== null ? safeText(currentContent) : currentText
  /** La version sélectionnée est-elle l'état actuel ? */
  const isLive = (v: Version) => (currentContent !== null ? v.content === currentContent : safeText(v.content) === currentText)

  const act = async (fn: () => Promise<void>) => {
    setError(null)
    setNotice(null)
    try {
      await fn()
    } catch (e) {
      setError(errorMessage(e))
    }
  }

  const restore = () =>
    act(async () => {
      if (!current) return
      const missing = await api.versionRestore(current.id)
      onRestored()
      await load()
      setNotice(
        `${versionName(current)} restaurée.${missing?.length ? ` Agents supprimés depuis, non rétablis : ${missing.join(', ')}.` : ''} L’état d’avant reste dans l’historique (« avant restauration »).`,
      )
    })

  return (
    <>
      <Button type="button" variant="outline" size="sm" onClick={() => setOpen(true)}>
        <History className="size-3.5" /> Historique
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="flex max-h-[90vh] w-[95vw] flex-col gap-3 overflow-hidden sm:max-w-6xl">
          <DialogHeader>
            <DialogTitle>Historique des versions</DialogTitle>
            <DialogDescription>
              {isPipeline
                ? 'Chaque exécution note la version du pipeline qu’elle utilise : structure, réglages et configuration des agents. Comparez deux versions, voyez leurs résultats et revenez en arrière.'
                : 'Une version est enregistrée automatiquement à chaque modification. Comparez avec l’état actuel et restaurez si besoin.'}
            </DialogDescription>
          </DialogHeader>
          {onSnapshot && (
            <form
              className="flex flex-wrap items-center gap-2"
              onSubmit={(e) => {
                e.preventDefault()
                void act(async () => {
                  await onSnapshot(label.trim())
                  setLabel('')
                  await load()
                })
              }}
            >
              <Input className="h-8 w-64" placeholder="Nom de la version (facultatif)" aria-label="Nom de la version" value={label} onChange={(e) => setLabel(e.target.value)} />
              <Button size="sm" type="submit">
                Enregistrer la version actuelle
              </Button>
            </form>
          )}
          <div className="grid min-h-0 flex-1 gap-3 sm:grid-cols-[250px_1fr]">
            <ul className="max-h-[60vh] overflow-y-auto rounded-md border p-1" data-testid="version-list">
              {versions.length === 0 && <li className="p-2 text-xs text-muted-foreground">Aucune version enregistrée pour l’instant.</li>}
              {versions.map((v) => {
                const r = runs[v.id]
                return (
                  <li key={v.id}>
                    <button type="button" onClick={() => setSelected(v.id)} className={cn('w-full rounded px-2 py-1.5 text-left text-xs hover:bg-accent/60', selected === v.id && 'bg-accent')}>
                      <div className="flex items-center gap-1.5 font-medium">
                        <span>{versionName(v)}</span>
                        {isLive(v) && <span className="rounded bg-state-success/15 px-1 text-[10px] font-normal text-state-success">actuelle</span>}
                      </div>
                      <div className="text-muted-foreground">{new Date(v.created_at).toLocaleString('fr-FR')}</div>
                      {r && (
                        <div className="text-muted-foreground">
                          {r.runs} exécution{r.runs > 1 ? 's' : ''}
                          {r.succeeded > 0 && <span className="text-state-success"> · {r.succeeded} réussie{r.succeeded > 1 ? 's' : ''}</span>}
                          {r.failed > 0 && <span className="text-state-error"> · {r.failed} en échec</span>}
                        </div>
                      )}
                      {evals[v.id] && evals[v.id].average !== null && (
                        <div className="text-muted-foreground" title="Dernière campagne du jeu de tests sur cette version">
                          Jeu de tests : <span className={(evals[v.id].average ?? 0) >= 7 ? 'text-state-success' : (evals[v.id].average ?? 0) >= 4 ? 'text-state-waiting' : 'text-state-error'}>{(evals[v.id].average ?? 0).toFixed(1)}/10</span>
                        </div>
                      )}
                    </button>
                  </li>
                )
              })}
            </ul>
            <div className="flex min-h-0 flex-col gap-2 overflow-hidden">
              {current && (
                <div className="flex flex-wrap items-center gap-2 text-xs">
                  {renaming !== null ? (
                    <form
                      className="flex items-center gap-1"
                      onSubmit={(e) => {
                        e.preventDefault()
                        void act(async () => {
                          await api.versionRename(current.id, renaming)
                          setRenaming(null)
                          await load()
                        })
                      }}
                    >
                      <Input autoFocus className="h-7 w-48 text-xs" aria-label="Nouveau nom" value={renaming} onChange={(e) => setRenaming(e.target.value)} />
                      <Button size="sm" type="submit" className="h-7">
                        OK
                      </Button>
                    </form>
                  ) : (
                    <button type="button" className="flex items-center gap-1 text-muted-foreground hover:text-foreground" title="Nommer cette version" onClick={() => setRenaming(current.label)}>
                      <Pencil className="size-3" /> {current.label ? 'Renommer' : 'Nommer'}
                    </button>
                  )}
                  <label className="ml-auto flex items-center gap-1.5 text-muted-foreground">
                    Comparer avec
                    <select className="h-7 rounded-md border bg-background px-1.5 text-xs text-foreground" aria-label="Comparer avec" value={other ? against : CURRENT} onChange={(e) => setAgainst(e.target.value)}>
                      <option value={CURRENT}>l’état actuel</option>
                      {versions
                        .filter((v) => v.id !== current.id)
                        .map((v) => (
                          <option key={v.id} value={v.id}>
                            {versionName(v)}
                          </option>
                        ))}
                    </select>
                  </label>
                </div>
              )}
              <div className="min-h-0 flex-1 overflow-y-auto">
                {current ? (
                  <DiffView before={safeText(current.content)} after={other ? safeText(other.content) : nowText} beforeLabel={versionName(current)} afterLabel={other ? versionName(other) : 'État actuel'} />
                ) : (
                  <p className="text-sm text-muted-foreground">Sélectionnez une version.</p>
                )}
              </div>
            </div>
          </div>
          {error && <p className="text-sm text-destructive">{error}</p>}
          {notice && <p className="text-sm text-state-success">{notice}</p>}
          <div className="flex flex-wrap items-center gap-3">
            <Button disabled={!current || isLive(current)} onClick={() => void restore()}>
              <RotateCcw className="size-4" /> Restaurer {current ? versionName(current) : 'cette version'}
            </Button>
            {isPipeline && <p className="text-xs text-muted-foreground">La restauration rétablit aussi les instructions, modèles, outils et options des agents du pipeline.</p>}
          </div>
        </DialogContent>
      </Dialog>
    </>
  )
}
