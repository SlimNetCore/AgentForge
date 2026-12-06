import { Undo2 } from 'lucide-react'
import { useState } from 'react'

import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { api, errorMessage, type AssistantChange, type UndoReport } from '@/lib/api'

import { undoSummary } from './approvals'

/** Sous une réponse qui a modifié la plateforme : voir ce qui a changé, puis tout remettre comme avant ce tour. */
export function UndoButton({ sessionId, turnId, count, undone, disabled, onDone }: { sessionId: string; turnId: string; count: number; undone: boolean; disabled: boolean; onDone: () => void }) {
  const [open, setOpen] = useState(false)
  const [changes, setChanges] = useState<AssistantChange[]>([])
  const [report, setReport] = useState<UndoReport | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const show = async () => {
    setReport(null)
    setError(null)
    setOpen(true)
    try {
      setChanges(await api.assistantTurnChanges(sessionId, turnId))
    } catch (e) {
      setError(errorMessage(e))
    }
  }
  const undo = async () => {
    setBusy(true)
    setError(null)
    try {
      setReport(await api.assistantTurnUndo(sessionId, turnId))
      onDone()
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setBusy(false)
    }
  }

  return (
    <>
      {undone ? (
        !open && (
          <p className="mt-2 text-xs text-muted-foreground">{report && report.skipped.length > 0 ? `Changements annulés en partie : ${report.skipped.length} élément${report.skipped.length > 1 ? 's' : ''} laissé${report.skipped.length > 1 ? 's' : ''} tel${report.skipped.length > 1 ? 's' : ''} quel${report.skipped.length > 1 ? 's' : ''}.` : 'Les changements de ce tour ont été annulés.'}</p>
        )
      ) : (
        <Button size="xs" variant="outline" className="mt-2" disabled={disabled} onClick={() => void show()} data-testid="undo-button">
          <Undo2 className="size-3" /> Annuler ces changements ({count})
        </Button>
      )}
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Annuler les changements de ce tour ?</DialogTitle>
            <DialogDescription>Ce que l’Assistant a créé est supprimé, ce qu’il a modifié est remis comme avant. Ce qu’un collègue a changé depuis n’est jamais écrasé : l’élément est laissé et signalé.</DialogDescription>
          </DialogHeader>
          <ul className="grid gap-1 text-sm">
            {changes.map((c, i) => (
              <li key={i}>• {c.label}</li>
            ))}
          </ul>
          {report && (
            <div className="grid gap-1 rounded-md border p-2 text-sm" data-testid="undo-report">
              <p>{undoSummary(report)}</p>
              {report.skipped.map((s) => (
                <p key={s} className="text-xs text-muted-foreground">
                  Laissé : {s}
                </p>
              ))}
            </div>
          )}
          {error && <p className="text-sm text-destructive">{error}</p>}
          <DialogFooter>
            <Button variant="ghost" onClick={() => setOpen(false)}>
              {report ? 'Fermer' : 'Garder'}
            </Button>
            {!report && (
              <Button variant="destructive" disabled={busy || changes.length === 0} onClick={() => void undo()}>
                Annuler ces changements
              </Button>
            )}
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  )
}
