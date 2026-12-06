import { Ban, Download, ShieldCheck, UserCheck } from 'lucide-react'
import { useCallback, useEffect, useMemo, useState } from 'react'

import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { api, errorMessage, type AuditEntry } from '@/lib/api'
import type { Pipeline } from '@/lib/types'
import { cn } from '@/lib/utils'

interface Guardrails {
  blocked_tools: string[]
  confirm_tools: string[]
  redact_secrets: boolean
  redact_pii: boolean
}

const NONE: Guardrails = { blocked_tools: [], confirm_tools: [], redact_secrets: false, redact_pii: false }
/** Outils qui agissent hors de l'application ou de façon difficile à annuler : proposés en premier. */
const RISKY = ['shell_run', 'git_push', 'pr_create', 'pr_comment', 'issue_comment', 'issue_transition', 'git_commit', 'fs_write', 'fs_edit', 'web_fetch']
const OUTCOME: Record<AuditEntry['outcome'], { label: string; color: string }> = {
  ok: { label: 'Exécuté', color: 'bg-state-success/15 text-state-success' },
  error: { label: 'Erreur', color: 'bg-state-error/15 text-state-error' },
  denied: { label: 'Refusé', color: 'bg-state-waiting/15 text-state-waiting' },
}

const csvCell = (v: string | number) => `"${String(v).replace(/"/g, '""')}"`

/** Garde-fous d'un pipeline : outils interdits, accords obligatoires, masquage, et journal d'audit des actions. */
export function GuardrailsDialog({ pipeline }: { pipeline: Pipeline }) {
  const [open, setOpen] = useState(false)
  const [cfg, setCfg] = useState<Guardrails>(NONE)
  const [catalog, setCatalog] = useState<string[]>([])
  const [audit, setAudit] = useState<AuditEntry[]>([])
  const [filter, setFilter] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [saved, setSaved] = useState(false)
  const key = `guardrails:${pipeline.id}`

  const load = useCallback(async () => {
    const [v, tools, log] = await Promise.all([api.settingsGet<Partial<Guardrails>>(key), api.toolCatalog(), api.auditList(pipeline.id)])
    setCfg({ ...NONE, ...(v ?? {}) })
    setCatalog(tools.map((t) => t.name))
    setAudit(log)
  }, [key, pipeline.id])
  useEffect(() => {
    void load().catch((e) => setError(errorMessage(e)))
  }, [load, open])

  const active = cfg.blocked_tools.length + cfg.confirm_tools.length + (cfg.redact_secrets ? 1 : 0) + (cfg.redact_pii ? 1 : 0)
  const ordered = useMemo(() => [...RISKY.filter((t) => catalog.includes(t)), ...catalog.filter((t) => !RISKY.includes(t)).sort()], [catalog])
  const save = async (next: Guardrails) => {
    setCfg(next)
    setError(null)
    try {
      await api.settingsSet(key, next)
      setSaved(true)
    } catch (e) {
      setError(errorMessage(e))
    }
  }
  /** Un outil est libre, soumis à accord, ou interdit : jamais les deux. */
  const setTool = (tool: string, state: 'free' | 'confirm' | 'blocked') =>
    save({
      ...cfg,
      blocked_tools: [...cfg.blocked_tools.filter((t) => t !== tool), ...(state === 'blocked' ? [tool] : [])],
      confirm_tools: [...cfg.confirm_tools.filter((t) => t !== tool), ...(state === 'confirm' ? [tool] : [])],
    })
  const stateOf = (tool: string) => (cfg.blocked_tools.includes(tool) ? 'blocked' : cfg.confirm_tools.includes(tool) ? 'confirm' : 'free')

  const shown = audit.filter((e) => !filter.trim() || `${e.agent_name} ${e.tool} ${e.detail} ${OUTCOME[e.outcome]?.label ?? e.outcome}`.toLowerCase().includes(filter.trim().toLowerCase()))
  const exportCsv = () => {
    const rows = [['date', 'exécution', 'agent', 'outil', 'issue', 'masqués', 'durée_ms', 'arguments'].join(';'), ...shown.map((e) => [e.created_at, e.task_id, e.agent_name, e.tool, e.outcome, e.redacted, e.duration_ms, e.detail].map(csvCell).join(';'))]
    const url = URL.createObjectURL(new Blob([`﻿${rows.join('\n')}`], { type: 'text/csv;charset=utf-8' }))
    const a = document.createElement('a')
    a.href = url
    a.download = `audit-${pipeline.name.replace(/[^\w-]+/g, '_')}.csv`
    a.click()
    URL.revokeObjectURL(url)
  }

  return (
    <>
      <Button size="sm" variant="outline" onClick={() => setOpen(true)} title="Garde-fous : outils interdits, accords obligatoires, masquage des secrets, journal d’audit">
        <ShieldCheck className="size-3.5" /> Garde-fous{active > 0 ? ` (${active})` : ''}
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="flex max-h-[90vh] flex-col overflow-hidden sm:max-w-4xl">
          <DialogHeader>
            <DialogTitle>Garde-fous — {pipeline.name}</DialogTitle>
            <DialogDescription>Ces règles s’appliquent à tous les agents du pipeline, y compris ceux à qui un agent délègue, et s’ajoutent aux réglages de chaque agent.</DialogDescription>
          </DialogHeader>
          <Tabs defaultValue="rules" className="min-h-0 flex-1 overflow-hidden">
            <TabsList>
              <TabsTrigger value="rules">Règles</TabsTrigger>
              <TabsTrigger value="audit">Journal d’audit ({audit.length})</TabsTrigger>
            </TabsList>
            <TabsContent value="rules" className="grid max-h-[62vh] gap-4 overflow-y-auto pr-1">
              <div className="grid gap-2">
                <label className="flex items-start gap-2 rounded-md border p-2 text-sm">
                  <Switch checked={cfg.redact_secrets} onCheckedChange={(v) => void save({ ...cfg, redact_secrets: v })} aria-label="Masquer les secrets" />
                  <span>
                    Masquer les secrets
                    <span className="block text-xs text-muted-foreground">Clés API, jetons (GitHub, GitLab, Slack, AWS, Google, JWT), clés privées et mots de passe sont remplacés par « [masqué] » dans ce que les outils renvoient au modèle, dans la réponse de l’agent et dans le journal.</span>
                  </span>
                </label>
                <label className="flex items-start gap-2 rounded-md border p-2 text-sm">
                  <Switch checked={cfg.redact_pii} onCheckedChange={(v) => void save({ ...cfg, redact_pii: v })} aria-label="Masquer les données personnelles" />
                  <span>
                    Masquer les données personnelles
                    <span className="block text-xs text-muted-foreground">Adresses e-mail, numéros de téléphone, IBAN et numéros de carte bancaire. À éviter si un agent doit justement lire ou écrire ces données.</span>
                  </span>
                </label>
              </div>
              <div className="grid gap-1.5">
                <span className="text-sm font-medium">Outils</span>
                <p className="text-xs text-muted-foreground">
                  <UserCheck className="mr-1 inline size-3" />« Accord » : chaque appel attend votre feu vert. <Ban className="mr-1 ml-2 inline size-3" />« Interdit » : l’outil est retiré à tous les agents du pipeline.
                </p>
                <ul className="grid gap-1" data-testid="guard-tools">
                  {ordered.map((tool) => {
                    const st = stateOf(tool)
                    return (
                      <li key={tool} className="flex items-center gap-2 rounded-md border px-2 py-1 text-xs">
                        <code className="flex-1 truncate">{tool}</code>
                        <div className="flex overflow-hidden rounded-md border" role="group" aria-label={`Règle pour ${tool}`}>
                          {(['free', 'confirm', 'blocked'] as const).map((s) => (
                            <button
                              key={s}
                              type="button"
                              aria-pressed={st === s}
                              className={cn('px-2 py-0.5', st === s ? (s === 'blocked' ? 'bg-state-error/80 text-white' : s === 'confirm' ? 'bg-state-waiting/80 text-black' : 'bg-accent') : 'text-muted-foreground hover:bg-accent/60')}
                              onClick={() => void setTool(tool, s)}
                            >
                              {s === 'free' ? 'Libre' : s === 'confirm' ? 'Accord' : 'Interdit'}
                            </button>
                          ))}
                        </div>
                      </li>
                    )
                  })}
                  {ordered.length === 0 && <li className="text-xs text-muted-foreground">Aucun outil disponible.</li>}
                </ul>
              </div>
              {saved && <p className="text-xs text-state-success">Enregistré : appliqué dès la prochaine exécution.</p>}
            </TabsContent>
            <TabsContent value="audit" className="flex max-h-[62vh] flex-col gap-2 overflow-hidden">
              <div className="flex items-center gap-2">
                <Input className="h-8" placeholder="Filtrer : agent, outil, argument, issue…" aria-label="Filtrer le journal" value={filter} onChange={(e) => setFilter(e.target.value)} />
                <Button size="sm" variant="outline" disabled={shown.length === 0} onClick={exportCsv}>
                  <Download className="size-3.5" /> CSV
                </Button>
              </div>
              <div className="min-h-0 flex-1 overflow-auto rounded-md border" data-testid="audit-log">
                <table className="w-full text-xs">
                  <thead className="sticky top-0 bg-card text-left text-muted-foreground">
                    <tr>
                      <th className="p-1.5 font-medium">Date</th>
                      <th className="p-1.5 font-medium">Agent</th>
                      <th className="p-1.5 font-medium">Outil</th>
                      <th className="p-1.5 font-medium">Issue</th>
                      <th className="p-1.5 font-medium">Arguments</th>
                    </tr>
                  </thead>
                  <tbody>
                    {shown.map((e) => (
                      <tr key={e.id} className="border-t align-top">
                        <td className="p-1.5 whitespace-nowrap text-muted-foreground">{new Date(e.created_at).toLocaleString('fr-FR', { dateStyle: 'short', timeStyle: 'medium' })}</td>
                        <td className="p-1.5 whitespace-nowrap">{e.agent_name}</td>
                        <td className="p-1.5 whitespace-nowrap">
                          <code>{e.tool}</code>
                        </td>
                        <td className="p-1.5 whitespace-nowrap">
                          <span className={cn('rounded px-1', OUTCOME[e.outcome]?.color)}>{OUTCOME[e.outcome]?.label ?? e.outcome}</span>
                          {e.redacted > 0 && <span className="ml-1 rounded bg-sky-500/15 px-1 text-sky-300" title="Secrets ou données personnelles masqués dans le résultat">{e.redacted} masqué{e.redacted > 1 ? 's' : ''}</span>}
                        </td>
                        <td className="max-w-80 truncate p-1.5 font-mono text-muted-foreground" title={e.detail}>
                          {e.detail}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
                {shown.length === 0 && <p className="p-3 text-xs text-muted-foreground">{audit.length === 0 ? 'Aucune action enregistrée : le journal se remplit à chaque appel d’outil des agents de ce pipeline.' : 'Aucune entrée ne correspond au filtre.'}</p>}
              </div>
              <p className="text-xs text-muted-foreground">Chaque appel d’outil est consigné : qui, quand, avec quels arguments, et s’il a été exécuté, refusé par un humain ou en erreur. Les 500 dernières actions sont affichées.</p>
            </TabsContent>
          </Tabs>
          {error && <p className="text-sm text-destructive">{error}</p>}
        </DialogContent>
      </Dialog>
    </>
  )
}
