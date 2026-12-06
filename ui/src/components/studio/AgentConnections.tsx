import { Database, Plug } from 'lucide-react'
import { useEffect, useState } from 'react'

import { CONNECTION_KINDS, connectionSummary, loadConnections, type Connection } from '@/components/settings/ConnectionsCard'
import { Label } from '@/components/ui/label'
import { api, errorMessage } from '@/lib/api'
import type { KnowledgeBase } from '@/lib/types'

/** Les serveurs MCP choisis pour un agent sont rangés avec ses connexions, sous ce préfixe (`mcp:-` = aucun). */
const MCP = 'mcp:'
const MCP_NONE = 'mcp:-'

type McpMode = 'all' | 'some' | 'none'

/** Connexions propres à l'agent : cochez celles qu'il utilise. Aucune = connecteurs globaux des Paramètres. */
export function AgentConnections({ agentId, onChanged }: { agentId: string; onChanged: () => void }) {
  const [all, setAll] = useState<Connection[]>([])
  const [kbs, setKbs] = useState<KnowledgeBase[]>([])
  const [kbLinks, setKbLinks] = useState<Record<string, string[]>>({})
  const [servers, setServers] = useState<string[]>([])
  const [mine, setMine] = useState<string[]>([])
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    void Promise.all([loadConnections(), api.agentConnectionsGet(agentId), api.settingsGet<{ servers?: { name: string }[] }>('mcp_servers'), api.kbList(), api.kbAgentsAll()])
      .then(([a, m, s, k, links]) => {
        if (cancelled) return
        setAll(a)
        setKbs(k)
        setKbLinks(links)
        setMine(m)
        setServers((s?.servers ?? []).map((x) => x.name).filter(Boolean))
      })
      .catch((e) => !cancelled && setError(errorMessage(e)))
    return () => {
      cancelled = true
    }
  }, [agentId])

  const toggleKb = (kbId: string) => {
    const cur = kbLinks[kbId] ?? []
    const next = cur.includes(agentId) ? cur.filter((x) => x !== agentId) : [...cur, agentId]
    setKbLinks({ ...kbLinks, [kbId]: next })
    api.kbAgentsSet(kbId, next).then(onChanged).catch((e) => setError(errorMessage(e)))
  }

  const save = (next: string[]) => {
    setMine(next)
    setError(null)
    api
      .agentConnectionsSet(agentId, next)
      .then(onChanged)
      .catch((e) => setError(errorMessage(e)))
  }

  const conns = mine.filter((id) => !id.startsWith(MCP))
  const mcp = mine.filter((id) => id.startsWith(MCP))
  const mode: McpMode = mcp.length === 0 ? 'all' : mcp.includes(MCP_NONE) ? 'none' : 'some'
  const pickedServers = mcp.filter((id) => id !== MCP_NONE).map((id) => id.slice(MCP.length))

  const toggle = (id: string) => save(mine.includes(id) ? mine.filter((x) => x !== id) : [...mine, id])
  const setMode = (m: McpMode) => {
    if (m === 'all') save(conns)
    else if (m === 'none') save([...conns, MCP_NONE])
    // « Certains » part de tous les serveurs cochés : l'utilisateur décoche ceux dont l'agent n'a pas besoin.
    else save([...conns, ...servers.map((s) => MCP + s)])
  }
  const toggleServer = (name: string) => {
    const next = pickedServers.includes(name) ? pickedServers.filter((s) => s !== name) : [...pickedServers, name]
    save([...conns, ...(next.length === 0 ? [MCP_NONE] : next.map((s) => MCP + s))])
  }

  // Dans l'ordre où elles ont été cochées : c'est cet ordre que suit l'exécution.
  const chosen = conns.map((id) => all.find((c) => c.id === id)).filter((c): c is Connection => !!c)
  // Un seul dossier de travail, un seul dépôt et un seul Jira sont pris en compte : le premier coché l'emporte.
  const writable = chosen.filter((c) => c.kind === 'local_folder' && !c.read_only)
  const forges = chosen.filter((c) => c.kind === 'github' || c.kind === 'gitlab')
  const missing = pickedServers.filter((s) => !servers.includes(s))

  return (
    <div className="grid gap-4">
      <div className="grid gap-2">
        <Label>Connexions de l’agent</Label>
        {all.length === 0 ? (
          <p className="text-xs text-muted-foreground">Aucune connexion définie. Créez-en dans « Connecteurs & Paramètres » (dossier, fichier, GitHub, GitLab, Jira) pour les attribuer agent par agent.</p>
        ) : (
          all.map((c) => {
            const Icon = (CONNECTION_KINDS.find((k) => k.value === c.kind) ?? CONNECTION_KINDS[0]).icon
            return (
              <label key={c.id} className="flex items-start gap-2 rounded-md border p-2 text-sm">
                <input type="checkbox" className="mt-1" checked={conns.includes(c.id)} onChange={() => toggle(c.id)} />
                <Icon className="mt-0.5 size-4 shrink-0 text-muted-foreground" />
                <span className="min-w-0">
                  <span className="block truncate font-medium">{c.name}</span>
                  <span className="block text-xs text-muted-foreground">{connectionSummary(c)}</span>
                </span>
              </label>
            )
          })
        )}
        <p className="text-xs text-muted-foreground">
          {conns.length === 0
            ? 'Aucune connexion cochée : cet agent utilise les connecteurs globaux et le dossier de travail commun.'
            : 'Cet agent n’utilise que les connexions cochées. Sans dossier modifiable coché, il écrit dans le dossier de l’exécution.'}
        </p>
        {writable.length > 1 && <p className="text-xs text-state-waiting">Plusieurs dossiers modifiables cochés : seul « {writable[0].name} » sert de dossier de travail.</p>}
        {forges.length > 1 && <p className="text-xs text-state-waiting">Plusieurs dépôts cochés : seul « {forges[0].name} » est utilisé.</p>}
      </div>

      <div className="grid gap-2" data-testid="agent-kbs">
        <Label>Bases de connaissance de l’agent</Label>
        {kbs.length === 0 ? (
          <p className="text-xs text-muted-foreground">Aucune base de connaissance. Créez-en dans l’onglet « Connaissance » : une fois indexée, elle apparaît ici.</p>
        ) : (
          kbs.map((kb) => {
            const own = kb.scope === 'agent' && kb.owner_id === agentId
            const checked = own || (kbLinks[kb.id] ?? []).includes(agentId)
            return (
              <label key={kb.id} className="flex items-center gap-2 rounded-md border p-2 text-sm">
                <input type="checkbox" checked={checked} disabled={own} onChange={() => toggleKb(kb.id)} />
                <Database className="size-4 shrink-0 text-muted-foreground" />
                <span className="truncate font-medium">{kb.name}</span>
                {own && <span className="text-xs text-muted-foreground">propre à cet agent</span>}
              </label>
            )
          })
        )}
      </div>

      <div className="grid gap-2" data-testid="agent-mcp">
        <Label>Serveurs MCP de l’agent</Label>
        {servers.length === 0 ? (
          <p className="text-xs text-muted-foreground">Aucun serveur MCP configuré. Ajoutez-en dans « Connecteurs & Paramètres » pour les attribuer agent par agent.</p>
        ) : (
          <>
            <div className="flex gap-1 rounded-md border p-1 text-xs" role="radiogroup" aria-label="Serveurs MCP utilisés">
              {(
                [
                  ['all', 'Tous'],
                  ['some', 'Certains'],
                  ['none', 'Aucun'],
                ] as [McpMode, string][]
              ).map(([m, label]) => (
                <button
                  key={m}
                  type="button"
                  role="radio"
                  aria-checked={mode === m}
                  onClick={() => mode !== m && setMode(m)}
                  className={`flex-1 rounded px-2 py-1 ${mode === m ? 'bg-primary text-primary-foreground' : 'text-muted-foreground hover:bg-muted'}`}
                >
                  {label}
                </button>
              ))}
            </div>
            {mode === 'some' &&
              servers.map((name) => (
                <label key={name} className="flex items-center gap-2 rounded-md border p-2 text-sm">
                  <input type="checkbox" checked={pickedServers.includes(name)} onChange={() => toggleServer(name)} />
                  <Plug className="size-4 shrink-0 text-muted-foreground" />
                  <span className="truncate font-medium">{name}</span>
                </label>
              ))}
            <p className="text-xs text-muted-foreground">
              {mode === 'all'
                ? `Cet agent reçoit les outils de tous les serveurs MCP configurés (${servers.length}).`
                : mode === 'none'
                  ? 'Cet agent n’utilise aucun serveur MCP.'
                  : `Cet agent ne reçoit que les outils des serveurs cochés (${pickedServers.filter((s) => servers.includes(s)).length} sur ${servers.length}).`}
            </p>
            {missing.length > 0 && <p className="text-xs text-state-waiting">Serveur(s) choisi(s) mais absent(s) des Paramètres : {missing.join(', ')}.</p>}
          </>
        )}
      </div>
      {error && <p className="text-xs text-destructive">{error}</p>}
    </div>
  )
}
