import { FolderInput } from 'lucide-react'
import { useEffect, useState } from 'react'

import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { FolderInput as FolderField } from '@/components/FolderInput'
import { Label } from '@/components/ui/label'
import { api, errorMessage } from '@/lib/api'
import type { ImportReport } from '@/lib/types'
import { useAppStore } from '@/stores/app'

const Line = ({ label, items }: { label: string; items: string[] }) =>
  items.length > 0 ? (
    <li>
      <b>{label}</b> ({items.length}) : {items.join(', ')}
    </li>
  ) : null

/** Import d'un projet qui contient déjà une pipeline agentique (.claude, .github ou .opencode). */
export function ImportDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (o: boolean) => void }) {
  const { refreshAgents, refreshPipelines } = useAppStore()
  const [dir, setDir] = useState(() => localStorage.getItem('af.importDir') ?? '')
  const [found, setFound] = useState<{ file: string; pipelines: string[]; agents: number; skills: number; exported_at: string }[]>([])
  useEffect(() => {
    if (!open || !dir.trim()) return setFound([])
    localStorage.setItem('af.importDir', dir)
    void api.packageList(dir).then(setFound).catch(() => setFound([]))
  }, [open, dir])
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [report, setReport] = useState<ImportReport | null>(null)

  const run = async () => {
    setBusy(true)
    setError(null)
    setReport(null)
    try {
      setReport(await api.pipelineImport(dir))
      await Promise.all([refreshAgents(), refreshPipelines()])
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[90vh] overflow-y-auto sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>Importer une pipeline agentique</DialogTitle>
          <DialogDescription>
            Choisissez un paquet AgentForge (<code>.agentforge.json</code>, ou le dossier qui le contient) : tout est recréé à l’identique (agents, skills, liens, réglages, MCP, espace). Sinon, choisissez la racine d’un projet (ou directement son dossier <code>.claude</code>, <code>.github</code> ou <code>.opencode</code>). Tout est importé d’un bloc : un pipeline
            réunit tous les agents avec leurs skills, et leurs interactions sont déduites des commandes et prompts d’orchestration, des fichiers d’instructions (CLAUDE.md, AGENTS.md) et des agents qui en citent d’autres.
          </DialogDescription>
        </DialogHeader>
        <div className="grid gap-1.5">
          <Label htmlFor="import-dir">Dossier à importer</Label>
          <div className="flex gap-2">
            <FolderField id="import-dir" value={dir} onChange={setDir} placeholder="Dossier du projet" />
            <Button disabled={busy || !dir.trim()} onClick={() => void run()}>
              <FolderInput className="size-4" /> {busy ? 'Import…' : 'Importer'}
            </Button>
          </div>
        </div>
        {found.length > 0 && (
          <div className="grid gap-1 rounded-md border p-2 text-xs">
            <span className="text-muted-foreground">Paquets trouvés dans ce dossier (cliquer pour choisir) :</span>
            {found.map((p) => (
              <button key={p.file} type="button" onClick={() => setDir(p.file)} className="rounded px-2 py-1 text-left hover:bg-accent/60">
                <b>{p.pipelines.join(', ') || 'Sans nom'}</b> — {p.agents} agent(s), {p.skills} skill(s) · exporté le {p.exported_at.slice(0, 10)}
              </button>
            ))}
          </div>
        )}
        {error && <p className="text-sm text-destructive">{error}</p>}
        {report && (
          <div className="grid gap-2 rounded-md border p-3 text-sm">
            <p className="text-state-success">Import terminé — format : {report.formats.join(', ') || '—'}</p>
            <ul className="grid gap-1">
              <Line label="Agents créés" items={report.agents_created} />
              <Line label="Agents déjà présents (réutilisés)" items={report.agents_reused} />
              <Line label="Skills créés" items={report.skills_created} />
              <Line label="Skills déjà présents (réutilisés)" items={report.skills_reused} />
              <Line label="Pipelines créés" items={report.pipelines_created} />
            </ul>
            {report.warnings.length > 0 && (
              <div className="rounded bg-state-waiting/10 p-2 text-xs text-state-waiting">
                {report.warnings.map((w) => (
                  <div key={w}>{w}</div>
                ))}
              </div>
            )}
          </div>
        )}
      </DialogContent>
    </Dialog>
  )
}
