import { Trash2 } from 'lucide-react'
import { useState, type ReactNode } from 'react'

import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { errorMessage } from '@/lib/api'

interface Props {
  /** Titre de la fenêtre, ex. « Supprimer l'agent Alice ? ». */
  title: string
  /** Ce qui sera perdu, en clair. */
  description: ReactNode
  /** Options supplémentaires (case à cocher…), affichées sous la description. */
  children?: ReactNode
  onConfirm: () => Promise<unknown>
  /** Contenu du bouton déclencheur ; par défaut une corbeille. */
  trigger?: ReactNode
  triggerTitle?: string
  variant?: 'destructive' | 'ghost' | 'outline'
  size?: 'sm' | 'icon' | 'icon-xs' | 'default'
  confirmLabel?: string
  disabled?: boolean
  className?: string
}

/** Bouton de suppression avec confirmation : rien n'est effacé sans un second clic explicite. */
export function ConfirmDelete({ title, description, children, onConfirm, trigger, triggerTitle = 'Supprimer', variant = 'ghost', size = 'icon', confirmLabel = 'Supprimer', disabled, className }: Props) {
  const [open, setOpen] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const run = async () => {
    setBusy(true)
    setError(null)
    try {
      await onConfirm()
      setOpen(false)
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setBusy(false)
    }
  }

  return (
    <>
      <Button
        type="button"
        variant={variant}
        size={size}
        title={triggerTitle}
        disabled={disabled}
        className={className}
        onClick={(e) => {
          e.stopPropagation()
          setError(null)
          setOpen(true)
        }}
      >
        {trigger ?? <Trash2 className="size-4" />}
      </Button>
      <Dialog open={open} onOpenChange={(o) => !busy && setOpen(o)}>
        <DialogContent className="sm:max-w-md" onClick={(e) => e.stopPropagation()}>
          <DialogHeader>
            <DialogTitle>{title}</DialogTitle>
            <DialogDescription className="sr-only">Confirmation de suppression</DialogDescription>
          </DialogHeader>
          <div className="text-sm text-muted-foreground">{description}</div>
          {children}
          {error && <p className="text-sm text-destructive">{error}</p>}
          <DialogFooter>
            <Button variant="outline" disabled={busy} onClick={() => setOpen(false)}>
              Annuler
            </Button>
            <Button variant="destructive" disabled={busy} onClick={() => void run()}>
              <Trash2 className="size-4" /> {busy ? 'Suppression…' : confirmLabel}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  )
}
