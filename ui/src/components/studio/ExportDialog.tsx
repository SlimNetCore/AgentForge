import { FileText, FolderOutput } from 'lucide-react'
import { useEffect, useState } from 'react'

import { SimpleSelect } from '@/components/SimpleSelect'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { FolderInput } from '@/components/FolderInput'
import { Label } from '@/components/ui/label'
import { api, errorMessage } from '@/lib/api'
import type { ExportFile, ExportTarget } from '@/lib/types'
import { cn } from '@/lib/utils'
import { useAppStore } from '@/stores/app'

type Target = ExportTarget | 'agentforge'

const TARGETS: { value: Target; label: string; hint: string }[] = [
  { value: 'agentforge', label: 'Paquet AgentForge (tout)', hint: 'Un fichier .agentforge.json : agents, skills, MCP, connexions, espace de travail, réglages. Se réimporte tel quel dans AgentForge.' },
  { value: 'claude', label: 'Claude Code', hint: '.claude/agents, .claude/skills, .claude/commands' },
  { value: 'copilot', label: 'GitHub Copilot', hint: '.github/agents, .github/skills, .github/prompts' },
  { value: 'opencode', label: 'OpenCode', hint: '.opencode/agents, .opencode/skills, .opencode/commands' },
]

/** Export de pipelines vers les formats natifs d'outils de codage agentiques (skills adaptés à l'outil). */
export function ExportDialog({ open, onOpenChange, initialPipelineId }: { open: boolean; onOpenChange: (o: boolean) => void; initialPipelineId: string | null }) {
  const pipelines = useAppStore((s) => s.pipelines)
  const [selected, setSelected] = useState<string[]>([])
  const [target, setTarget] = useState<Target>('agentforge')
  const [includeEnv, setIncludeEnv] = useState(false)
  const [files, setFiles] = useState<ExportFile[]>([])
  const [shown, setShown] = useState<string | null>(null)
  const [dest, setDest] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [done, setDone] = useState<string[] | null>(null)
  const [busy, setBusy] = useState(false)

  useEffect(() => {
    if (open) {
      setSelected(initialPipelineId ? [initialPipelineId] : [])
      setDone(null)
      setError(null)
    }
  }, [open, initialPipelineId])

  useEffect(() => {
    if (!open || selected.length === 0) {
      setFiles([])
      return
    }
    let cancelled = false
    const load = target === 'agentforge' ? api.packagePreview(selected, includeEnv).then((content): ExportFile[] => [{ path: 'paquet.agentforge.json', content }]) : api.pipelineExportPreview(selected, target)
    load
      .then((f) => {
        if (cancelled) return
        setFiles(f)
        setShown(f[0]?.path ?? null)
        setError(null)
      })
      .catch((e) => !cancelled && setError(errorMessage(e)))
    return () => {
      cancelled = true
    }
  }, [open, selected, target, includeEnv])

  const toggle = (id: string) => setSelected((s) => (s.includes(id) ? s.filter((x) => x !== id) : [...s, id]))
  const current = files.find((f) => f.path === shown)

  const run = async () => {
    setBusy(true)
    setError(null)
    try {
      setDone(target === 'agentforge' ? await api.packageExport(selected, includeEnv, dest) : await api.pipelineExport(selected, target, dest))
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="flex max-h-[90vh] w-[95vw] flex-col gap-3 overflow-hidden sm:max-w-4xl">
        <DialogHeader>
          <DialogTitle>Exporter des pipelines</DialogTitle>
          <DialogDescription>« Paquet AgentForge » exporte toute la configuration pour la rejouer ici ou sur une autre machine. Les autres formats génèrent agents, skills et commandes pour un outil tiers.</DialogDescription>
        </DialogHeader>

        <div className="grid gap-3 sm:grid-cols-2">
          <div className="grid gap-1.5">
            <Label>Pipelines</Label>
            <div className="max-h-28 overflow-y-auto rounded-md border p-2">
              {pipelines.map((p) => (
                <label key={p.id} className="flex items-center gap-2 py-0.5 text-sm">
                  <input type="checkbox" checked={selected.includes(p.id)} onChange={() => toggle(p.id)} />
                  {p.name}
                </label>
              ))}
            </div>
          </div>
          <div className="grid gap-1.5">
            <Label>Outil cible</Label>
            <SimpleSelect value={target} onChange={setTarget} options={TARGETS.map((t) => ({ value: t.value, label: t.label }))} />
            <p className="text-xs text-muted-foreground">{TARGETS.find((t) => t.value === target)?.hint}</p>
          </div>
        </div>

        {target === 'agentforge' && (
          <label className="flex items-start gap-2 text-xs text-muted-foreground">
            <input type="checkbox" className="mt-0.5" checked={includeEnv} onChange={(e) => setIncludeEnv(e.target.checked)} />
            <span>
              Inclure les variables d’environnement des serveurs MCP (peuvent contenir des jetons en clair). Les clés API et les jetons du trousseau ne sont jamais exportés ; les bases de connaissances
              ne sont pas incluses (à réindexer).
            </span>
          </label>
        )}

        <div className="grid min-h-0 flex-1 gap-3 sm:grid-cols-[260px_1fr]">
          <ul className="max-h-[34vh] overflow-y-auto rounded-md border p-1 sm:max-h-none">
            {files.length === 0 && <li className="p-2 text-xs text-muted-foreground">Sélectionnez au moins un pipeline.</li>}
            {files.map((f) => (
              <li key={f.path}>
                <button
                  type="button"
                  onClick={() => setShown(f.path)}
                  className={cn('flex w-full items-center gap-1.5 rounded px-2 py-1 text-left text-xs hover:bg-accent/60', shown === f.path && 'bg-accent')}
                >
                  <FileText className="size-3.5 shrink-0" />
                  <span className="truncate" title={f.path}>
                    {f.path}
                  </span>
                </button>
              </li>
            ))}
          </ul>
          <pre className="max-h-[34vh] overflow-auto rounded-md bg-black/30 p-3 text-xs whitespace-pre-wrap sm:max-h-none">{current?.content ?? ''}</pre>
        </div>

        <div className="grid gap-1.5">
          <Label htmlFor="export-dest">{target === 'agentforge' ? 'Dossier où écrire le paquet' : 'Dossier du projet cible (racine)'}</Label>
          <div className="flex gap-2">
            <FolderInput id="export-dest" value={dest} onChange={setDest} placeholder="Dossier du projet cible" />
            <Button disabled={busy || !dest.trim() || files.length === 0} onClick={() => void run()}>
              <FolderOutput className="size-4" /> Exporter {files.length > 0 && `(${files.length})`}
            </Button>
          </div>
        </div>
        {error && <p className="text-sm text-destructive">{error}</p>}
        {done && (
          <p className="text-sm text-state-success">
            {done.length} fichier(s) écrit(s) dans {dest}.
          </p>
        )}
      </DialogContent>
    </Dialog>
  )
}
