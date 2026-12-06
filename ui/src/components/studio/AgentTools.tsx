import { useEffect, useState } from 'react'

import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import { api, errorMessage } from '@/lib/api'

interface ToolInfo {
  name: string
  description: string
}

/** Permissions d'outils de l'agent : tous, ou une liste cochée. Enregistré à chaque changement. */
export function AgentTools({ agentId }: { agentId: string }) {
  const [catalog, setCatalog] = useState<ToolInfo[]>([])
  /** `null` = tous les outils. */
  const [allowed, setAllowed] = useState<string[] | null>(null)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    void Promise.all([api.toolCatalog(agentId), api.agentToolsGet(agentId)])
      .then(([c, a]) => {
        if (cancelled) return
        setCatalog(c)
        setAllowed(a)
      })
      .catch((e) => !cancelled && setError(errorMessage(e)))
    return () => {
      cancelled = true
    }
  }, [agentId])

  const save = (next: string[] | null) => {
    setAllowed(next)
    setError(null)
    api.agentToolsSet(agentId, next).catch((e) => setError(errorMessage(e)))
  }
  const toggle = (name: string) => {
    const cur = allowed ?? []
    save(cur.includes(name) ? cur.filter((t) => t !== name) : [...cur, name])
  }

  return (
    <div className="grid gap-2">
      <Label>Outils autorisés</Label>
      <label className="flex items-center gap-2 text-sm">
        <Switch checked={allowed === null} onCheckedChange={(all) => save(all ? null : catalog.map((t) => t.name))} />
        Tous les outils disponibles
      </label>
      {allowed !== null && (
        <div className="grid gap-1">
          {catalog.length === 0 && <p className="text-xs text-muted-foreground">Aucun outil disponible.</p>}
          {catalog.map((t) => (
            <label key={t.name} className="flex items-start gap-2 rounded-md border p-2 text-sm" title={t.description}>
              <input type="checkbox" className="mt-1" checked={allowed.includes(t.name)} onChange={() => toggle(t.name)} />
              <span className="min-w-0">
                <code className="text-xs">{t.name}</code>
                <span className="block truncate text-xs text-muted-foreground">{t.description}</span>
              </span>
            </label>
          ))}
          {allowed.length === 0 && <p className="text-xs text-state-waiting">Aucun outil coché : l’agent ne peut que rédiger du texte (et consigner ses décisions).</p>}
        </div>
      )}
      <p className="text-xs text-muted-foreground">Les skills qui limitent les outils s’appliquent en plus. La consignation des décisions reste toujours possible.</p>
      {error && <p className="text-xs text-destructive">{error}</p>}
    </div>
  )
}
