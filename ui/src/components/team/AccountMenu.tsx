import { LogOut, Wifi, WifiOff } from 'lucide-react'

import { cn } from '@/lib/utils'
import { ROLE_LABELS, useSession } from '@/stores/session'

/** Membre connecté à l'espace d'équipe, état du lien en direct et déconnexion. Rien en mode local. */
export function AccountMenu({ wide }: { wide: string }) {
  const user = useSession((s) => s.user)
  const connected = useSession((s) => s.connected)
  const relay = useSession((s) => s.relay)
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
        {connected && relay !== 'off' && (
          <span data-testid="relay-state" className={cn('block truncate text-[11px]', relay === 'on' ? 'text-emerald-600' : 'text-amber-600')} title={relay === 'on' ? 'Vos exécutions avec un agent « Claude Code (abonnement) » utilisent votre abonnement, par cette application (laissez-la ouverte).' : 'Installez le CLI « claude » et connectez-vous (claude puis /login) pour utiliser votre abonnement.'}>
            {relay === 'on' ? 'Abonnement Claude : actif' : 'CLI claude introuvable'}
          </span>
        )}
      </span>
      <button type="button" title="Se déconnecter" aria-label="Se déconnecter" onClick={() => void signOut()} className={cn('rounded p-1 text-muted-foreground hover:bg-accent hover:text-foreground', wide)}>
        <LogOut className="size-3.5" />
      </button>
    </div>
  )
}
