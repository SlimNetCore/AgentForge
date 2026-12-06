import { Wand2 } from 'lucide-react'
import { useState } from 'react'

import { SimpleSelect } from '@/components/SimpleSelect'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Label } from '@/components/ui/label'
import { api, errorMessage } from '@/lib/api'
import { PROVIDERS } from '@/lib/providers'
import type { Agent, LlmProvider, Pipeline } from '@/lib/types'
import { ModelPicker } from './ModelPicker'

/** Met tous les agents d'un pipeline sur le même fournisseur et le même modèle, en un clic. */
export function ModelAllDialog({ pipeline, agents, onDone }: { pipeline: Pipeline; agents: Agent[]; onDone: () => void }) {
  const [open, setOpen] = useState(false)
  const [provider, setProvider] = useState<LlmProvider>('gemini')
  const [model, setModel] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [done, setDone] = useState<number | null>(null)

  const apply = async () => {
    setBusy(true)
    setError(null)
    try {
      for (const a of agents) await api.agentUpdate({ ...a, provider, model: model.trim() })
      setDone(agents.length)
      onDone()
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setBusy(false)
    }
  }

  return (
    <>
      <Button size="sm" variant="outline" disabled={agents.length === 0} title="Mettre tous les agents du pipeline sur le même modèle" onClick={() => { setDone(null); setOpen(true) }}>
        <Wand2 className="size-3.5" /> Modèle
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="sm:max-w-lg">
          <DialogHeader>
            <DialogTitle>Même modèle pour tout le pipeline — {pipeline.name}</DialogTitle>
            <DialogDescription>
              Remplace le fournisseur et le modèle des {agents.length} agents de ce pipeline. Les autres réglages (instructions, outils, skills) ne changent pas. Un agent partagé avec un autre
              pipeline est modifié partout.
            </DialogDescription>
          </DialogHeader>
          <div className="grid gap-3">
            <div className="grid gap-1.5">
              <Label>Fournisseur</Label>
              <SimpleSelect<LlmProvider> value={provider} onChange={(p) => { setProvider(p); setModel('') }} options={PROVIDERS} />
            </div>
            <div className="grid gap-1.5">
              <Label>Modèle</Label>
              <ModelPicker provider={provider} value={model} onChange={setModel} />
            </div>
          </div>
          {error && <p className="text-sm text-destructive">{error}</p>}
          {done !== null && <p className="text-sm text-state-success">{done} agent(s) mis à jour.</p>}
          <div>
            <Button disabled={busy || !model.trim()} onClick={() => void apply()}>
              {busy ? 'Application…' : 'Appliquer à tous les agents'}
            </Button>
          </div>
        </DialogContent>
      </Dialog>
    </>
  )
}
