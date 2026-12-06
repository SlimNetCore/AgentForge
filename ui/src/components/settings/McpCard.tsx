import { Trash2 } from 'lucide-react'
import { useEffect, useState } from 'react'

import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Textarea } from '@/components/ui/textarea'
import { api, errorMessage } from '@/lib/api'

export interface McpServer {
  name: string
  command: string
  args: string[]
  env: Record<string, string>
}

interface Row {
  name: string
  /** Commande et arguments sur une ligne, ex. `npx -y @modelcontextprotocol/server-filesystem C:/docs`. */
  line: string
  /** Variables d'environnement, une par ligne : `CLE=valeur`. */
  env: string
  result?: { ok: boolean; text: string }
}

const splitLine = (line: string): string[] => [...line.matchAll(/"([^"]*)"|(\S+)/g)].map((m) => m[1] ?? m[2])
const quote = (s: string) => (/\s/.test(s) ? `"${s}"` : s)

const toServer = (r: Row): McpServer => {
  const [command = '', ...args] = splitLine(r.line)
  const env: Record<string, string> = {}
  for (const l of r.env.split('\n')) {
    const i = l.indexOf('=')
    if (i > 0) env[l.slice(0, i).trim()] = l.slice(i + 1).trim()
  }
  return { name: r.name.trim(), command, args, env }
}
const toRow = (s: McpServer): Row => ({
  name: s.name,
  line: [s.command, ...(s.args ?? [])].map(quote).join(' '),
  env: Object.entries(s.env ?? {}).map(([k, v]) => `${k}=${v}`).join('\n'),
})

/** Serveurs MCP : leurs outils s'ajoutent à ceux des agents, sous le nom `mcp__serveur__outil`. */
export function McpCard() {
  const [rows, setRows] = useState<Row[]>([])
  const [msg, setMsg] = useState<string | null>(null)
  useEffect(() => {
    void api.settingsGet<{ servers?: McpServer[] }>('mcp_servers').then((v) => setRows((v?.servers ?? []).map(toRow)))
  }, [])
  const set = (i: number, patch: Partial<Row>) => setRows((rs) => rs.map((r, k) => (k === i ? { ...r, ...patch } : r)))

  const test = async (i: number) => {
    set(i, { result: { ok: true, text: 'Connexion…' } })
    try {
      const tools = await api.mcpTest(toServer(rows[i]))
      set(i, { result: { ok: true, text: `${tools.length} outil(s) : ${tools.join(', ') || '—'}` } })
    } catch (e) {
      set(i, { result: { ok: false, text: errorMessage(e) } })
    }
  }

  const save = async () => {
    const servers = rows.map(toServer).filter((s) => s.name && s.command)
    if (new Set(servers.map((s) => s.name)).size !== servers.length) return setMsg('Deux serveurs portent le même nom.')
    try {
      await api.settingsSet('mcp_servers', { servers })
      setMsg('Enregistré — pris en compte à la prochaine exécution.')
    } catch (e) {
      setMsg(errorMessage(e))
    }
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle>Serveurs MCP</CardTitle>
        <CardDescription>
          Branchez des outils externes sans écrire de connecteur. Chaque serveur est un programme lancé sur cette machine (transport stdio) ; ses outils deviennent disponibles pour les agents et apparaissent dans « Outils autorisés ».
          Les variables d’environnement sont enregistrées en clair dans la base de l’application.
        </CardDescription>
      </CardHeader>
      <CardContent className="grid gap-3">
        {rows.map((r, i) => (
          <div key={i} className="grid gap-2 rounded-md border p-3">
            <div className="grid gap-2 sm:grid-cols-[12rem_1fr_auto]">
              <Input value={r.name} placeholder="Nom (ex. fichiers)" onChange={(e) => set(i, { name: e.target.value })} />
              <Input value={r.line} placeholder="npx -y @modelcontextprotocol/server-filesystem C:/docs" onChange={(e) => set(i, { line: e.target.value })} />
              <Button variant="ghost" size="icon" title="Retirer" onClick={() => setRows(rows.filter((_, k) => k !== i))}>
                <Trash2 className="size-4" />
              </Button>
            </div>
            <Textarea rows={2} className="font-mono text-xs" value={r.env} placeholder={'Variables d’environnement (facultatif), une par ligne :\nCLE=valeur'} onChange={(e) => set(i, { env: e.target.value })} />
            <div className="flex flex-wrap items-center gap-2">
              <Button size="sm" variant="outline" disabled={!r.name.trim() || !r.line.trim()} onClick={() => void test(i)}>
                Tester
              </Button>
              {r.result && <span className={`text-xs ${r.result.ok ? 'text-state-success' : 'text-destructive'}`}>{r.result.text}</span>}
            </div>
          </div>
        ))}
        <div className="flex items-center gap-2">
          <Button variant="outline" onClick={() => setRows([...rows, { name: '', line: '', env: '' }])}>
            Ajouter un serveur
          </Button>
          <Button onClick={() => void save()}>Enregistrer</Button>
          {msg && <span className="text-sm text-muted-foreground">{msg}</span>}
        </div>
      </CardContent>
    </Card>
  )
}
