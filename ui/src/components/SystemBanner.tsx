import { AlertTriangle } from 'lucide-react'
import { useEffect, useState } from 'react'

import { Button } from '@/components/ui/button'
import { api, errorMessage } from '@/lib/api'
import { useAppStore } from '@/stores/app'

type Status = Awaited<ReturnType<typeof api.systemStatus>>

/** Bandeau d'alerte : disque presque plein, base vide alors qu'une sauvegarde contient des données. */
export function SystemBanner() {
  const [s, setS] = useState<Status | null>(null)
  const [msg, setMsg] = useState<string | null>(null)
  const setView = useAppStore((a) => a.setView)

  useEffect(() => {
    const load = () => void api.systemStatus().then(setS).catch(() => undefined)
    load()
    const t = window.setInterval(load, 120_000)
    return () => window.clearInterval(t)
  }, [])
  if (!s) return null

  const lowDisk = s.disk_free_mb !== null && s.disk_free_mb < 2048
  const empty = s.best_backup !== null && !s.restore_pending
  if (!lowDisk && !empty && !s.restore_pending && !msg) return null

  return (
    <div className="grid gap-1 border-b bg-state-waiting/10 px-4 py-2 text-sm text-state-waiting">
      {lowDisk && (
        <div className="flex flex-wrap items-center gap-2">
          <AlertTriangle className="size-4" />
          Espace disque faible : {s.disk_free_mb} Mo libres. Les compilations et les agents peuvent échouer. Nettoyez les fichiers des exécutions dans Réglages.
          <Button size="xs" variant="outline" onClick={() => setView('settings')}>
            Ouvrir les réglages
          </Button>
        </div>
      )}
      {empty && s.best_backup && (
        <div className="flex flex-wrap items-center gap-2">
          <AlertTriangle className="size-4" />
          La base est vide, mais une sauvegarde du {s.best_backup.modified} contient {s.best_backup.agents} agent(s) et {s.best_backup.pipelines} pipeline(s).
          <Button
            size="xs"
            onClick={() =>
              void api
                .backupRestore(s.best_backup?.file ?? '')
                .then(() => setMsg('Restauration programmée : fermez puis relancez l’application.'))
                .catch((e) => setMsg(errorMessage(e)))
            }
          >
            Restaurer cette sauvegarde
          </Button>
        </div>
      )}
      {(s.restore_pending || msg) && <div>{msg ?? 'Restauration programmée : fermez puis relancez l’application.'}</div>}
    </div>
  )
}
