import { Ban, CheckCircle2, Clock, Hand, Loader2, XCircle, type LucideIcon } from 'lucide-react'

import type { TaskStatus } from '@/lib/types'
import { TASK_COLORS, TASK_LABELS } from '@/lib/ui'
import { cn } from '@/lib/utils'

/** Une icône par état : la couleur n'est jamais le seul indice. */
export const TASK_ICONS: Record<TaskStatus, LucideIcon> = {
  pending: Clock,
  running: Loader2,
  succeeded: CheckCircle2,
  failed: XCircle,
  cancelled: Ban,
}

const CHIP = 'inline-flex shrink-0 items-center gap-1 rounded-full px-2 py-0.5 text-xs font-medium whitespace-nowrap'

/** État d'une exécution : même couleur, même icône et même libellé partout. */
export function TaskBadge({ status, className }: { status: TaskStatus; className?: string }) {
  const Icon = TASK_ICONS[status]
  return (
    <span data-testid="task-badge" data-status={status} className={cn(CHIP, TASK_COLORS[status], className)}>
      <Icon className={cn('size-3', status === 'running' && 'animate-spin')} />
      {TASK_LABELS[status]}
    </span>
  )
}

/** Une personne est attendue (validation, question, point d'arrêt). */
export function WaitingBadge({ children = 'Vous êtes attendu', className }: { children?: string; className?: string }) {
  return (
    <span data-testid="waiting-badge" className={cn(CHIP, 'bg-state-waiting/15 text-state-waiting', className)}>
      <Hand className="size-3" />
      {children}
    </span>
  )
}
