import type { LucideIcon } from 'lucide-react'
import type { ReactNode } from 'react'

import { cn } from '@/lib/utils'

/** État vide : dit ce que l'écran montrera, et propose l'action qui le remplit. */
export function EmptyState({
  icon: Icon,
  title,
  children,
  action,
  className,
}: {
  icon: LucideIcon
  title: string
  children: ReactNode
  action?: ReactNode
  className?: string
}) {
  return (
    <div data-testid="empty-state" className={cn('grid justify-items-center gap-2 rounded-lg border border-dashed px-4 py-6 text-center', className)}>
      <Icon className="size-6 text-muted-foreground" />
      <div className="text-sm font-medium">{title}</div>
      <p className="max-w-md text-xs text-muted-foreground">{children}</p>
      {action && <div className="mt-1 flex flex-wrap justify-center gap-2">{action}</div>}
    </div>
  )
}
