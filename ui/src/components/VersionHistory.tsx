import { History, RotateCcw } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'

import { DiffView } from '@/components/DiffView'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { api, errorMessage } from '@/lib/api'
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
  onSnapshot?: () => Promise<void>
}

/** Bouton « Historique » : liste des versions, comparaison avec l'état actuel, restauration. */
export function VersionHistory({ entityType, entityId, currentText, toText, onRestored, onSnapshot }: Props) {
  const [open, setOpen] = useState(false)
  const [versions, setVersions] = useState<Version[]>([])
  const [selected, setSelected] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)

  const load = useCallback(async () => {
    const v = await api.versionsList(entityType, entityId)
    setVersions(v)
    setSelected((s) => (s && v.some((x) => x.id === s) ? s : (v[0]?.id ?? null)))
  }, [entityType, entityId])
  useEffect(() => {
    if (open) void load().catch((e) => setError(errorMessage(e)))
  }, [open, load])

  const current = versions.find((v) => v.id === selected)
  const safeText = (content: string) => {
    try {
      return toText(content)
    } catch {
      return content
    }
  }

  const restore = async () => {
    if (!current) return
    setError(null)
    try {
      await api.versionRestore(current.id)
      onRestored()
      await load()
    } catch (e) {
      setError(errorMessage(e))
    }
  }

  return (
    <>
      <Button type="button" variant="outline" size="sm" onClick={() => setOpen(true)}>
        <History className="size-3.5" /> Historique
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="flex max-h-[90vh] w-[95vw] flex-col gap-3 overflow-hidden sm:max-w-5xl">
          <DialogHeader>
            <DialogTitle>Historique des versions</DialogTitle>
            <DialogDescription>
              {entityType === 'pipeline'
                ? 'Enregistrez une version avant un changement important ; vous pourrez comparer et revenir en arrière.'
                : 'Une version est enregistrée automatiquement à chaque modification. Comparez avec l’état actuel et restaurez si besoin.'}
            </DialogDescription>
          </DialogHeader>
          {onSnapshot && (
            <div>
              <Button size="sm" onClick={() => void onSnapshot().then(load).catch((e) => setError(errorMessage(e)))}>
                Enregistrer la version actuelle
              </Button>
            </div>
          )}
          <div className="grid min-h-0 flex-1 gap-3 sm:grid-cols-[220px_1fr]">
            <ul className="max-h-[60vh] overflow-y-auto rounded-md border p-1">
              {versions.length === 0 && <li className="p-2 text-xs text-muted-foreground">Aucune version enregistrée pour l’instant.</li>}
              {versions.map((v) => (
                <li key={v.id}>
                  <button type="button" onClick={() => setSelected(v.id)} className={cn('w-full rounded px-2 py-1.5 text-left text-xs hover:bg-accent/60', selected === v.id && 'bg-accent')}>
                    <div className="font-medium">{new Date(v.created_at).toLocaleString('fr-FR')}</div>
                    {v.label && <div className="text-muted-foreground">{v.label}</div>}
                  </button>
                </li>
              ))}
            </ul>
            <div className="min-h-0 overflow-y-auto">
              {current ? (
                <DiffView before={safeText(current.content)} after={currentText} beforeLabel="Version sélectionnée" afterLabel="État actuel" />
              ) : (
                <p className="text-sm text-muted-foreground">Sélectionnez une version.</p>
              )}
            </div>
          </div>
          {error && <p className="text-sm text-destructive">{error}</p>}
          <div>
            <Button disabled={!current} onClick={() => void restore()}>
              <RotateCcw className="size-4" /> Restaurer cette version
            </Button>
          </div>
        </DialogContent>
      </Dialog>
    </>
  )
}
