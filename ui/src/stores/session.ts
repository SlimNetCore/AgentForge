import { create } from 'zustand'

import { httpTransport, resume, setTransport, teamRequest } from '@/lib/transport'

export type TeamRole = 'admin' | 'editor' | 'operator' | 'viewer'

export interface TeamUser {
  id: string | null
  email?: string
  name: string
  role: TeamRole
}

export const ROLE_LABELS: Record<TeamRole, string> = { admin: 'Administrateur', editor: 'Éditeur', operator: 'Opérateur', viewer: 'Lecteur' }

const inTauri = () => '__TAURI_INTERNALS__' in window

/** Appels locaux de l'application de bureau pour le relais de l'abonnement (jamais dans un navigateur). */
const desktopRelay = {
  available: async () => (await import('@tauri-apps/api/core')).invoke<boolean>('llm_relay_available'),
  run: async (id: string, request: unknown) => (await import('@tauri-apps/api/core')).invoke<{ response: unknown; usage: unknown }>('llm_relay_run', { id, request }),
  cancel: (id: string) => void import('@tauri-apps/api/core').then((m) => m.invoke('llm_relay_cancel', { id })).catch(() => undefined),
}
const params = new URLSearchParams(window.location.search)
// `?profil=b` : une seconde session dans le même navigateur (essais à deux comptes).
const KEY = `agentforge.team${params.get('profil') ? `:${params.get('profil')}` : ''}`

interface Stored {
  serverUrl: string
  token: string | null
}

function stored(): Stored | null {
  try {
    const raw = localStorage.getItem(KEY)
    return raw ? (JSON.parse(raw) as Stored) : null
  } catch {
    return null
  }
}

/** Adresse du serveur d'équipe, ou `null` en mode local. */
function initialServer(): string | null {
  // Essais en développement seulement : `?serveur=http://127.0.0.1:8788`. Jamais dans l'application livrée : un lien
  // piégé enverrait sinon la session ou le mot de passe d'un membre vers un autre serveur.
  const asked = import.meta.env.DEV ? params.get('serveur') : null
  if (asked) return asked
  const saved = stored()?.serverUrl
  if (saved) return saved
  // Interface servie par un serveur d'équipe : c'est lui.
  if (!inTauri() && !import.meta.env.DEV) return window.location.origin
  return null
}

interface SessionState {
  /** `null` : mode local (application de bureau sur ses propres données). */
  serverUrl: string | null
  token: string | null
  user: TeamUser | null
  /** Lien en direct avec le serveur. */
  connected: boolean
  /** Abonnement Claude de ce poste offert à l'espace : actif, CLI introuvable, ou pas d'offre. */
  relay: 'on' | 'missing' | 'off'
  /** Incrémenté quand l'état en direct doit être relu (reprise après coupure). */
  resyncTick: number
  /** Vérifie la session enregistrée ; à appeler une fois au démarrage. */
  restore: () => Promise<void>
  signIn: (serverUrl: string, token: string, user: TeamUser) => void
  signOut: () => Promise<void>
  /** Rejoint un espace d'équipe : l'application redémarre sur son écran de connexion. */
  join: (serverUrl: string) => void
  /** Revient au mode local (application de bureau). */
  leave: () => void
}

const save = (s: Stored | null) => (s ? localStorage.setItem(KEY, JSON.stringify(s)) : localStorage.removeItem(KEY))

const server = initialServer()

export const useSession = create<SessionState>((set, get) => ({
  serverUrl: server,
  // Un jeton n'est présenté qu'au serveur qui l'a délivré.
  token: stored()?.serverUrl === server ? (stored()?.token ?? null) : null,
  user: null,
  connected: false,
  relay: 'off',
  resyncTick: 0,
  restore: async () => {
    const { serverUrl, token } = get()
    if (!serverUrl) return
    setTransport(
      httpTransport(serverUrl, {
        getToken: () => get().token,
        onUnauthorized: () => {
          // Session expirée ou fermée par un administrateur : on redemande la connexion, sans recharger la page.
          save({ serverUrl, token: null })
          set({ token: null, user: null, connected: false })
        },
        onStatus: (connected) => set({ connected }),
        onRelay: (relay) => set({ relay }),
        relay: inTauri() ? desktopRelay : undefined,
        onResync: () => set((s) => ({ resyncTick: s.resyncTick + 1 })),
      }),
    )
    if (!token) return
    try {
      const me = await teamRequest<{ id: string | null; name: string; role: TeamRole }>(serverUrl, '/api/team/me', undefined, token)
      set({ user: me })
    } catch {
      // Jeton refusé ou serveur injoignable : l'écran de connexion dira lequel.
      set({ user: null })
    }
  },
  signIn: (serverUrl, token, user) => {
    save({ serverUrl, token })
    set({ serverUrl, token, user })
    // Après une session expirée, le lien en direct était fermé : on le rouvre avec le nouveau jeton.
    resume()
  },
  signOut: async () => {
    const { serverUrl, token } = get()
    if (serverUrl && token) await teamRequest(serverUrl, '/api/team/logout', {}, token).catch(() => undefined)
    if (serverUrl) save({ serverUrl, token: null })
    set({ token: null, user: null, connected: false })
  },
  join: (serverUrl) => {
    save({ serverUrl: serverUrl.replace(/\/+$/, ''), token: null })
    window.location.reload()
  },
  leave: () => {
    save(null)
    sessionStorage.removeItem('agentforge.invite')
    window.location.href = window.location.pathname
  },
}))

/** Peut-on revenir au mode local ? Oui dans l'application de bureau ; non quand la page vient du serveur. */
export const canLeave = () => inTauri() || import.meta.env.DEV

/** L'interface parle-t-elle à un serveur d'équipe ? */
export const isTeam = () => useSession.getState().serverUrl !== null

/** Le rôle du membre connecté permet-il de modifier / de lancer ? Toujours vrai en mode local. */
export function useCan(action: 'run' | 'edit' | 'admin'): boolean {
  const team = useSession((s) => s.serverUrl !== null)
  const role = useSession((s) => s.user?.role)
  if (!team) return true
  if (!role) return false
  const level = { viewer: 0, operator: 1, editor: 2, admin: 3 }[role]
  return level >= { run: 1, edit: 2, admin: 3 }[action]
}
