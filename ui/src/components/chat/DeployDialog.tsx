import { Check, Rocket } from 'lucide-react'
import { useEffect, useState } from 'react'

import { FolderInput } from '@/components/FolderInput'
import { MultiSelect } from '@/components/MultiSelect'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import { api, errorMessage, type AppExport } from '@/lib/api'
import type { KnowledgeBase } from '@/lib/types'
import { useAppStore } from '@/stores/app'

interface Props {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** Agent présélectionné (celui du chat en cours). */
  agentId: string
  kbs: KnowledgeBase[]
  /** Agents auxquels chaque base est attribuée. */
  links: Record<string, string[]>
}

/** Exporte des agents et leurs bases de connaissance en application autonome : chat web, API et documentation Swagger. */
export function DeployDialog({ open, onOpenChange, agentId, kbs, links }: Props) {
  const agents = useAppStore((s) => s.agents)
  const [name, setName] = useState('')
  const [description, setDescription] = useState('')
  const [selected, setSelected] = useState<string[]>([agentId])
  const [dest, setDest] = useState('')
  const [port, setPort] = useState('8787')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [done, setDone] = useState<AppExport | null>(null)
  const [started, setStarted] = useState(false)

  useEffect(() => {
    if (!open) return
    setSelected([agentId])
    setDone(null)
    setError(null)
    setStarted(false)
  }, [open, agentId])

  // Bases attribuées explicitement ou possédées ; celles d'une équipe sont résolues à l'export.
  const basesOf = (id: string) => kbs.filter((k) => (k.scope === 'agent' && k.owner_id === id) || (links[k.id] ?? []).includes(id)).length
  const portNumber = Number(port)
  const validPort = Number.isInteger(portNumber) && portNumber >= 1024 && portNumber <= 65535
  const valid = name.trim() && selected.length > 0 && dest.trim() && validPort

  const run = async () => {
    setBusy(true)
    setError(null)
    try {
      setDone(await api.appExport({ name: name.trim(), description, agentIds: selected, dest: dest.trim(), port: portNumber }))
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setBusy(false)
    }
  }

  const url = done ? `http://localhost:${done.port}` : ''

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>Exporter en application autonome</DialogTitle>
        </DialogHeader>

        {done ? (
          <div className="grid gap-3 text-sm" data-testid="deploy-done">
            <p className="flex items-start gap-2 text-state-success">
              <Check className="mt-0.5 size-4 shrink-0" />
              <span>
                Application créée : {done.agents} agent(s), {done.knowledge_bases} base(s), {done.files.toLocaleString('fr-FR')} fichier(s), {done.chunks.toLocaleString('fr-FR')} extrait(s).
              </span>
            </p>
            <div className="rounded-md border p-2 font-mono text-xs break-all">{done.dir}</div>
            <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
              <dt className="text-muted-foreground">Chat</dt>
              <dd className="font-mono">{url}/</dd>
              <dt className="text-muted-foreground">Documentation Swagger</dt>
              <dd className="font-mono">{url}/docs</dd>
              <dt className="text-muted-foreground">OpenAPI</dt>
              <dd className="font-mono">{url}/openapi.json</dd>
            </dl>
            <div>
              <div className="mb-1 text-xs font-medium">À prévoir sur la machine de déploiement</div>
              {done.requirements.length === 0 ? (
                <p className="text-xs text-muted-foreground">Rien de plus : l’application fonctionne hors ligne.</p>
              ) : (
                <ul className="list-disc pl-5 text-xs text-muted-foreground">
                  {done.requirements.map((r) => (
                    <li key={r}>{r}</li>
                  ))}
                </ul>
              )}
              <p className="mt-2 text-xs text-muted-foreground">
                Les clés ne sont pas copiées dans le dossier. Sur ce poste, celles enregistrées dans AgentForge sont réutilisées. Le fichier LISEZMOI.md du dossier explique comment protéger et exposer l’API.
              </p>
            </div>
            {started && <p className="text-xs text-state-success">Serveur lancé dans une fenêtre à part ; le chat s’ouvre dans votre navigateur.</p>}
            {error && <p className="text-xs text-destructive">{error}</p>}
            <DialogFooter>
              <Button variant="outline" onClick={() => setDone(null)}>
                Modifier
              </Button>
              <Button
                disabled={started}
                onClick={() =>
                  void api
                    .appExportStart(done.dir)
                    .then(() => setStarted(true))
                    .catch((e) => setError(errorMessage(e)))
                }
              >
                <Rocket className="size-3.5" /> Lancer maintenant
              </Button>
            </DialogFooter>
          </div>
        ) : (
          <div className="grid gap-3">
            <p className="text-xs text-muted-foreground">
              Crée un dossier autonome contenant les agents choisis, leurs bases de connaissance indexées et un serveur : une page de chat, une API REST et sa documentation Swagger. Il fonctionne sans AgentForge.
            </p>
            <div className="grid gap-1.5">
              <Label htmlFor="deploy-name">Nom de l’application</Label>
              <Input id="deploy-name" value={name} onChange={(e) => setName(e.target.value)} placeholder="Assistant contrats" />
            </div>
            <div className="grid gap-1.5">
              <Label htmlFor="deploy-desc">Présentation (affichée dans le chat et la documentation)</Label>
              <Textarea id="deploy-desc" rows={2} value={description} onChange={(e) => setDescription(e.target.value)} />
            </div>
            <div className="grid gap-1.5">
              <Label>Agents à embarquer</Label>
              <MultiSelect
                options={agents.map((a) => ({ value: a.id, label: a.name, description: `${a.role} · ${basesOf(a.id)} base(s) attribuée(s)` }))}
                selected={selected}
                onToggle={(id) => setSelected((cur) => (cur.includes(id) ? cur.filter((x) => x !== id) : [...cur, id]))}
                placeholder="Choisir les agents…"
                noun="agent(s)"
              />
              <p className="text-xs text-muted-foreground">Le premier agent coché répond par défaut. Chaque agent emporte toutes les bases qu’il peut interroger.</p>
            </div>
            <div className="grid grid-cols-[1fr_7rem] gap-3">
              <div className="grid gap-1.5">
                <Label htmlFor="deploy-dest">Dossier de destination</Label>
                <FolderInput id="deploy-dest" value={dest} onChange={setDest} placeholder="C:\applications" />
              </div>
              <div className="grid gap-1.5">
                <Label htmlFor="deploy-port">Port</Label>
                <Input id="deploy-port" inputMode="numeric" value={port} onChange={(e) => setPort(e.target.value)} aria-invalid={!validPort} />
              </div>
            </div>
            {!validPort && <p className="text-xs text-destructive">Le port doit être un nombre entre 1024 et 65535.</p>}
            {error && <p className="text-sm text-destructive">{error}</p>}
            <DialogFooter>
              <Button disabled={!valid || busy} onClick={() => void run()}>
                {busy ? 'Export en cours…' : 'Exporter'}
              </Button>
            </DialogFooter>
          </div>
        )}
      </DialogContent>
    </Dialog>
  )
}
