import { LayoutTemplate } from 'lucide-react'
import { useEffect, useState } from 'react'

import { SimpleSelect } from '@/components/SimpleSelect'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Label } from '@/components/ui/label'
import { api, errorMessage } from '@/lib/api'
import { PROVIDERS } from '@/lib/providers'
import { TEMPLATES, type PipelineTemplate } from '@/lib/templates'
import type { LlmProvider } from '@/lib/types'
import { edgeLabel } from '@/lib/ui'
import { useAppStore } from '@/stores/app'

import { ModelPicker } from './ModelPicker'


/** Bibliothèque de pipelines prêts à l'emploi : crée les agents, leurs permissions d'outils et les liens. */
export function TemplatesDialog({ onCreated, primary = false }: { onCreated: (pipelineId: string) => void; /** Répond aux demandes d'ouverture venues d'ailleurs. */ primary?: boolean }) {
  const { refreshAgents, refreshPipelines } = useAppStore()
  const requested = useAppStore((s) => s.templatesRequested)
  const [open, setOpen] = useState(false)

  useEffect(() => {
    if (!primary || !requested) return
    useAppStore.getState().requestTemplates(false)
    setOpen(true)
  }, [primary, requested])
  const [provider, setProvider] = useState<LlmProvider>('anthropic')
  const [model, setModel] = useState('claude-sonnet-5-5')
  const [busy, setBusy] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)

  const create = async (t: PipelineTemplate) => {
    setBusy(t.id)
    setError(null)
    try {
      const now = new Date().toISOString()
      const pipeline = await api.pipelineCreate(t.name, t.description)
      const ids: Record<string, string> = {}
      for (const [i, a] of t.agents.entries()) {
        const created = await api.agentCreate({
          id: crypto.randomUUID(),
          name: a.name,
          role: a.role,
          system_prompt: a.system_prompt,
          provider,
          model,
          temperature: 0.2,
          max_iterations: a.max_iterations ?? 10,
          pos_x: 80 + i * 300,
          pos_y: 120 + (i % 2) * 140,
          created_at: now,
          updated_at: now,
        })
        ids[a.key] = created.id
        if (a.tools) await api.agentToolsSet(created.id, a.tools)
        await api.pipelineAgentAdd(pipeline.id, created.id)
      }
      for (const e of t.edges) await api.edgeAdd(pipeline.id, ids[e.from], ids[e.to], e.kind, e.max_iterations ?? 3)
      await Promise.all([refreshAgents(), refreshPipelines()])
      setOpen(false)
      onCreated(pipeline.id)
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setBusy(null)
    }
  }

  return (
    <>
      <Button variant="outline" size="sm" onClick={() => setOpen(true)}>
        <LayoutTemplate className="size-3.5" /> Modèles
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="max-h-[90vh] overflow-y-auto sm:max-w-3xl">
          <DialogHeader>
            <DialogTitle>Pipelines prêts à l’emploi</DialogTitle>
            <DialogDescription>Chaque modèle crée ses agents, leurs outils autorisés et leurs liens. Tout reste modifiable ensuite dans le Studio.</DialogDescription>
          </DialogHeader>
          <div className="grid gap-3 sm:grid-cols-2">
            <div className="grid gap-1.5">
              <Label>Fournisseur des agents créés</Label>
              <SimpleSelect<LlmProvider> value={provider} onChange={setProvider} options={PROVIDERS} />
            </div>
            <div className="grid gap-1.5">
              <Label>Modèle</Label>
              <ModelPicker provider={provider} value={model} onChange={setModel} />
            </div>
          </div>
          <ul className="grid gap-3">
            {TEMPLATES.map((t) => (
              <li key={t.id} className="rounded-lg border p-3">
                <div className="flex items-start justify-between gap-3">
                  <div className="min-w-0">
                    <div className="font-medium">{t.name}</div>
                    <p className="text-sm text-muted-foreground">{t.description}</p>
                  </div>
                  <Button size="sm" disabled={busy !== null || !model.trim()} onClick={() => void create(t)}>
                    {busy === t.id ? 'Création…' : 'Créer'}
                  </Button>
                </div>
                <div className="mt-2 text-xs text-muted-foreground">
                  {t.edges.map((e, i) => {
                    const name = (k: string) => t.agents.find((a) => a.key === k)?.name ?? k
                    return (
                      <span key={i} className="mr-3 inline-block">
                        {name(e.from)} → {name(e.to)} <span className="opacity-70">({edgeLabel(e.kind)})</span>
                      </span>
                    )
                  })}
                </div>
                <p className="mt-1 text-xs">
                  <span className="text-muted-foreground">Exemple de consigne :</span> {t.example}
                </p>
              </li>
            ))}
          </ul>
          {error && <p className="text-sm text-destructive">{error}</p>}
        </DialogContent>
      </Dialog>
    </>
  )
}
