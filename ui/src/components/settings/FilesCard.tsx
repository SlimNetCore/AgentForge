import { RefreshCw } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'

import { ConfirmDelete } from '@/components/ConfirmDelete'
import { SimpleSelect } from '@/components/SimpleSelect'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { api, errorMessage } from '@/lib/api'
import { TASK_LABELS } from '@/lib/ui'
import type { TaskStatus } from '@/lib/types'

export interface RunFiles {
  task_id: string
  title: string | null
  status: string | null
  bytes: number
  files: number
  modified: string | null
  running: boolean
}
export interface WorkspaceUsage {
  runs_dir: string
  runs: RunFiles[]
  total_bytes: number
  temp_bytes: number
  temp_files: number
}

export const fmtBytes = (n: number) => (n >= 1_073_741_824 ? `${(n / 1_073_741_824).toFixed(1)} Go` : n >= 1_048_576 ? `${(n / 1_048_576).toFixed(1)} Mo` : n >= 1024 ? `${Math.round(n / 1024)} Ko` : `${n} octets`)

const AGES = [
  { value: '0', label: 'toutes les exécutions terminées' },
  { value: '1', label: 'de plus d’un jour' },
  { value: '7', label: 'de plus de 7 jours' },
  { value: '30', label: 'de plus de 30 jours' },
]

/** Fichiers laissés par les agents : inventaire par exécution, suppression ciblée ou par ancienneté. */
export function FilesCard() {
  const [usage, setUsage] = useState<WorkspaceUsage | null>(null)
  const [age, setAge] = useState('7')
  const [msg, setMsg] = useState<{ ok: boolean; text: string } | null>(null)

  const load = useCallback(() => {
    api
      .workspaceUsage()
      .then(setUsage)
      .catch((e) => setMsg({ ok: false, text: errorMessage(e) }))
  }, [])
  useEffect(load, [load])

  const clean = async (taskIds: string[], temp: boolean) => {
    const freed = await api.workspaceClean(taskIds, temp)
    setMsg({ ok: true, text: `${fmtBytes(freed)} libéré(s).` })
    load()
  }

  const limit = Date.now() - Number(age) * 86_400_000
  const runs = usage?.runs ?? []
  const old = runs.filter((r) => !r.running && (Number(age) === 0 || (r.modified ? new Date(r.modified).getTime() < limit : true)))
  const orphans = runs.filter((r) => r.title === null && !r.running)
  const oldBytes = old.reduce((s, r) => s + r.bytes, 0)

  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-center justify-between gap-2">
          Fichiers laissés par les agents
          <Button variant="ghost" size="icon" title="Actualiser" onClick={load}>
            <RefreshCw className="size-4" />
          </Button>
        </CardTitle>
        <CardDescription>
          Chaque exécution écrit ses fichiers (textes, images, PDF) dans son propre dossier. Seuls ces dossiers et les fichiers temporaires de l’application peuvent être supprimés ici : un dossier que vous avez choisi vous-même (dossier de travail
          personnalisé non isolé, connexion d’un agent) n’est jamais vidé.
        </CardDescription>
      </CardHeader>
      <CardContent className="grid gap-3">
        {usage && (
          <p className="text-sm">
            <b>{fmtBytes(usage.total_bytes)}</b> dans {runs.length} dossier(s) d’exécution
            {usage.temp_files > 0 && (
              <>
                {' '}
                · <b>{fmtBytes(usage.temp_bytes)}</b> de fichiers temporaires
              </>
            )}
            <span className="block truncate text-xs text-muted-foreground" title={usage.runs_dir}>
              {usage.runs_dir}
            </span>
          </p>
        )}

        <div className="flex flex-wrap items-center gap-2">
          <span className="text-sm">Supprimer les fichiers</span>
          <div className="w-64">
            <SimpleSelect value={age} onChange={setAge} options={AGES} />
          </div>
          <ConfirmDelete
            title={`Supprimer les fichiers de ${old.length} exécution(s) ?`}
            description={`${fmtBytes(oldBytes)} seront effacés définitivement. La trace des exécutions (étapes, échanges, sorties texte) est conservée ; seuls les fichiers produits disparaissent.`}
            onConfirm={() => clean(old.map((r) => r.task_id), false)}
            trigger={`Supprimer (${fmtBytes(oldBytes)})`}
            variant="outline"
            size="sm"
            disabled={old.length === 0}
          />
          {orphans.length > 0 && (
            <ConfirmDelete
              title={`Supprimer ${orphans.length} dossier(s) orphelin(s) ?`}
              description="Ces dossiers appartiennent à des exécutions qui n’existent plus dans l’application."
              onConfirm={() => clean(orphans.map((r) => r.task_id), false)}
              trigger={`Dossiers orphelins (${orphans.length})`}
              variant="outline"
              size="sm"
            />
          )}
          {usage && usage.temp_files > 0 && (
            <Button variant="outline" size="sm" onClick={() => void clean([], true).catch((e) => setMsg({ ok: false, text: errorMessage(e) }))}>
              Vider les temporaires ({usage.temp_files})
            </Button>
          )}
        </div>
        {msg && <p className={`text-sm ${msg.ok ? 'text-state-success' : 'text-destructive'}`}>{msg.text}</p>}

        {runs.length > 0 && (
          <div className="max-h-72 overflow-y-auto rounded-md border">
            <table className="w-full text-sm">
              <thead className="sticky top-0 bg-card text-left text-xs text-muted-foreground">
                <tr>
                  <th className="px-2 py-1.5 font-medium">Exécution</th>
                  <th className="px-2 py-1.5 font-medium">État</th>
                  <th className="px-2 py-1.5 font-medium">Fichiers</th>
                  <th className="px-2 py-1.5 font-medium">Taille</th>
                  <th className="px-2 py-1.5 font-medium">Modifié</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {runs.map((r) => (
                  <tr key={r.task_id} className="border-t">
                    <td className="max-w-64 truncate px-2 py-1" title={r.title ?? r.task_id}>
                      {r.title ?? <span className="text-muted-foreground">(exécution supprimée)</span>}
                    </td>
                    <td className="px-2 py-1 text-xs text-muted-foreground">{r.running ? 'en cours' : r.status ? (TASK_LABELS[r.status as TaskStatus] ?? r.status) : '—'}</td>
                    <td className="px-2 py-1 tabular-nums">{r.files}</td>
                    <td className="px-2 py-1 tabular-nums">{fmtBytes(r.bytes)}</td>
                    <td className="px-2 py-1 text-xs text-muted-foreground">{r.modified ? new Date(r.modified).toLocaleDateString('fr-FR') : '—'}</td>
                    <td className="px-1 py-0.5 text-right">
                      <ConfirmDelete
                        title="Supprimer les fichiers de cette exécution ?"
                        description={`${r.files} fichier(s), ${fmtBytes(r.bytes)}. La trace de l’exécution est conservée.`}
                        onConfirm={() => clean([r.task_id], false)}
                        size="icon-xs"
                        disabled={r.running}
                        triggerTitle={r.running ? 'Exécution en cours' : 'Supprimer ces fichiers'}
                      />
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
        {usage && runs.length === 0 && <p className="text-sm text-muted-foreground">Aucun fichier d’exécution pour l’instant.</p>}
      </CardContent>
    </Card>
  )
}
