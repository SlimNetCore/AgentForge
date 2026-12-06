import { LogOut, Wifi, WifiOff } from 'lucide-react'

import { cn } from '@/lib/utils'
import { ROLE_LABELS, useSession } from '@/stores/session'

/** Membre connecté à l'espace d'équipe, état du lien en direct et déconnexion. Rien en mode local. */
export function AccountMenu({ wide }: { wide: string }) {
  const user = useSession((s) => s.user)
  const connected = useSession((s) => s.connected)
  const signOut = useSession((s) => s.signOut)
  if (!user) return null
  return (
    <div data-testid="team-account" className="flex items-center gap-2 rounded-lg border px-2 py-1.5 text-sm">
      <span title={connected ? 'Relié au serveur d’équipe' : 'Lien avec le serveur interrompu : reprise automatique…'} className="shrink-0">
        {connected ? <Wifi className="size-4 text-emerald-500" /> : <WifiOff className="size-4 text-amber-500" />}
      </span>
      <span className={cn('min-w-0 flex-1', wide)}>
        <span className="block truncate font-medium">{user.name}</span>
        <span className="block truncate text-[11px] text-muted-foreground">{connected ? ROLE_LABELS[user.role] : 'Hors ligne…'}</span>
      </span>
      <button type="button" title="Se déconnecter" aria-label="Se déconnecter" onClick={() => void signOut()} className={cn('rounded p-1 text-muted-foreground hover:bg-accent hover:text-foreground', wide)}>
        <LogOut className="size-3.5" />
      </button>
    </div>
  )
}
