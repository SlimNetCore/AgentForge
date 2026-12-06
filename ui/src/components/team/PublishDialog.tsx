import { Upload } from 'lucide-react'
import { useState, type FormEvent } from 'react'

import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { SimpleSelect } from '@/components/SimpleSelect'
import { api, errorMessage } from '@/lib/api'
import { teamRequest } from '@/lib/transport'
import { useAppStore } from '@/stores/app'

import { publishSummary, spaceAddress, type PublishReport } from './publish'

/**
 * Publier un pipeline local vers un espace d'équipe : on se connecte à l'espace le temps de l'envoi, puis on se
 * déconnecte. L'e-mail et le mot de passe ne sont ni gardés ni écrits ; les clés API ne partent pas.
 */
export function PublishDialog() {
  const pipelines = useAppStore((s) => s.pipelines)
  const [open, setOpen] = useState(false)
  const [pipelineId, setPipelineId] = useState('')
  const [form, setForm] = useState({ address: '', email: '', password: '' })
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [done, setDone] = useState<string[] | null>(null)
  const chosen = pipelineId || pipelines[0]?.id || ''

  const submit = async (e: FormEvent) => {
    e.preventDefault()
    setBusy(true)
    setError(null)
    setDone(null)
    const address = spaceAddress(form.address)
    let token: string | null = null
    try {
      const info = await teamRequest<{ team?: boolean }>(address, '/api/team/info')
      if (!info?.team) throw 'Cette adresse ne répond pas comme un espace d’équipe AgentForge.'
      const opened = await teamRequest<{ token: string }>(address, '/api/team/login', { email: form.email, password: form.password })
      token = opened.token
      const data = await api.pipelineExportData(chosen)
      const report = await teamRequest<PublishReport>(address, '/api/rpc/pipeline_import_data', { package: data }, token)
      setDone(publishSummary(report))
      setForm((f) => ({ ...f, password: '' }))
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      // La session ouverte pour l'envoi se ferme toujours : rien ne reste connecté à l'espace.
      if (token) await teamRequest(address, '/api/team/logout', {}, token).catch(() => undefined)
      setBusy(false)
    }
  }

  return (
    <>
      <Button type="button" variant="outline" onClick={() => setOpen(true)} disabled={pipelines.length === 0} data-testid="publish-open">
        <Upload className="size-3.5" /> Publier un pipeline vers un espace
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="flex max-h-[90vh] w-[95vw] flex-col gap-3 overflow-y-auto sm:max-w-lg">
          <DialogHeader>
            <DialogTitle>Publier vers un espace d’équipe</DialogTitle>
            <DialogDescription>
              Envoie une copie du pipeline, de ses agents et de ses liens à l’espace : vos données locales restent en place. Les clés API, les mémoires et les réglages de cette machine ne partent pas. Vous devez avoir le droit de modifier dans l’espace.
            </DialogDescription>
          </DialogHeader>
          <form onSubmit={(e) => void submit(e)} className="grid gap-3">
            <div className="grid gap-1.5">
              <Label>Pipeline</Label>
              <SimpleSelect value={chosen} options={pipelines.map((p) => ({ value: p.id, label: p.name }))} onChange={setPipelineId} />
            </div>
            <div className="grid gap-1.5">
              <Label htmlFor="publish-address">Adresse de l’espace</Label>
              <Input id="publish-address" placeholder="https://agentforge.monequipe.fr" required value={form.address} onChange={(e) => setForm({ ...form, address: e.target.value })} />
            </div>
            <div className="grid gap-1.5">
              <Label htmlFor="publish-email">Votre e-mail dans l’espace</Label>
              <Input id="publish-email" type="email" autoComplete="off" required value={form.email} onChange={(e) => setForm({ ...form, email: e.target.value })} />
            </div>
            <div className="grid gap-1.5">
              <Label htmlFor="publish-password">Votre mot de passe (non conservé)</Label>
              <Input id="publish-password" type="password" autoComplete="off" required value={form.password} onChange={(e) => setForm({ ...form, password: e.target.value })} />
            </div>
            {error && <p role="alert" className="text-sm text-destructive">{error}</p>}
            {done && (
              <div role="status" data-testid="publish-done" className="grid gap-1 rounded-lg border bg-muted/40 p-2.5 text-sm">
                {done.map((line) => (
                  <p key={line}>{line}</p>
                ))}
              </div>
            )}
            <Button type="submit" disabled={busy || !chosen}>
              {busy ? 'Envoi…' : 'Publier'}
            </Button>
          </form>
        </DialogContent>
      </Dialog>
    </>
  )
}
