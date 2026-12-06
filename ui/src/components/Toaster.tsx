import { AlertTriangle, CheckCircle2, Info, X } from 'lucide-react'

import { cn } from '@/lib/utils'
import { useToasts } from '@/stores/prefs'

const ICONS = { success: CheckCircle2, error: AlertTriangle, info: Info }
const TONES = { success: 'text-state-success', error: 'text-state-error', info: 'text-sky-300' }

/** Messages éphémères en bas à droite : fin d'exécution, agent en attente, confirmation d'enregistrement. */
export function Toaster() {
  const { toasts, dismiss } = useToasts()
  return (
    <div className="pointer-events-none fixed right-4 bottom-4 z-[100] flex w-80 flex-col gap-2" role="status" aria-live="polite">
      {toasts.map((t) => {
        const Icon = ICONS[t.kind]
        return (
          <div key={t.id} className="pointer-events-auto flex items-start gap-2 rounded-lg border bg-popover p-3 text-sm text-popover-foreground shadow-lg">
            <Icon className={cn('mt-0.5 size-4 shrink-0', TONES[t.kind])} />
            <div className="min-w-0 flex-1">
              <div className="font-medium">{t.title}</div>
              {t.detail && <div className="mt-0.5 line-clamp-3 text-xs text-muted-foreground">{t.detail}</div>}
              {t.action && (
                <button
                  type="button"
                  className="mt-1 text-xs font-medium text-primary underline-offset-2 hover:underline"
                  onClick={() => {
                    t.action?.run()
                    dismiss(t.id)
                  }}
                >
                  {t.action.label}
                </button>
              )}
            </div>
            <button type="button" className="text-muted-foreground hover:text-foreground" title="Fermer" onClick={() => dismiss(t.id)}>
              <X className="size-3.5" />
            </button>
          </div>
        )
      })}
    </div>
  )
}
