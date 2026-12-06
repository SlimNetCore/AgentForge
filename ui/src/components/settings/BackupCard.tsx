import { DatabaseBackup } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'

import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { api, errorMessage } from '@/lib/api'
import { fmtBytes } from './FilesCard'

/** Sauvegardes de la base : liste, copie immédiate, restauration (appliquée au prochain démarrage). */
export function BackupCard() {
  const [items, setItems] = useState<Awaited<ReturnType<typeof api.backupList>>>([])
  const [msg, setMsg] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [confirm, setConfirm] = useState<string | null>(null)

  const load = useCallback(() => void api.backupList().then(setItems).catch((e) => setError(errorMessage(e))), [])
  useEffect(load, [load])

  const now = async () => {
    setError(null)
    try {
      await api.backupNow()
      setMsg('Sauvegarde créée.')
      load()
    } catch (e) {
      setError(errorMessage(e))
    }
  }
  const restore = async (file: string) => {
    setError(null)
    try {
      await api.backupRestore(file)
      setConfirm(null)
      setMsg('Restauration programmée : fermez puis relancez l’application. La base actuelle sera conservée dans « sauvegardes/avant-restauration-… ».')
    } catch (e) {
      setError(errorMessage(e))
    }
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle>Sauvegardes de la base</CardTitle>
        <CardDescription>Une copie est faite à chaque démarrage (les 10 dernières sont gardées). Restaurer remplace la base au prochain lancement, sans rien supprimer.</CardDescription>
      </CardHeader>
      <CardContent className="grid gap-3">
        <div>
          <Button size="sm" variant="outline" onClick={() => void now()}>
            <DatabaseBackup className="size-3.5" /> Sauvegarder maintenant
          </Button>
        </div>
        {items.length === 0 && <p className="text-xs text-muted-foreground">Aucune sauvegarde pour l’instant.</p>}
        <ul className="grid gap-1 text-xs">
          {items.map((b) => (
            <li key={b.file} className="flex flex-wrap items-center gap-2 rounded border p-2">
              <span className="font-mono">{b.file.split(/[\\/]/).pop()}</span>
              <span className="text-muted-foreground">
                {b.modified} · {fmtBytes(b.size)} · {b.agents < 0 ? 'illisible' : `${b.agents} agent(s), ${b.pipelines} pipeline(s)`}
              </span>
              <span className="ml-auto flex gap-1">
                {confirm === b.file ? (
                  <>
                    <Button size="xs" onClick={() => void restore(b.file)}>
                      Confirmer la restauration
                    </Button>
                    <Button size="xs" variant="ghost" onClick={() => setConfirm(null)}>
                      Annuler
                    </Button>
                  </>
                ) : (
                  <Button size="xs" variant="outline" disabled={b.agents < 0} onClick={() => setConfirm(b.file)}>
                    Restaurer
                  </Button>
                )}
              </span>
            </li>
          ))}
        </ul>
        {msg && <p className="text-xs text-state-success">{msg}</p>}
        {error && <p className="text-xs text-destructive">{error}</p>}
      </CardContent>
    </Card>
  )
}
