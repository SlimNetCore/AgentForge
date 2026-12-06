import { create } from 'zustand'

const KEY = 'agentforge.onboarding'

interface Saved {
  /** Le guide a déjà été montré au moins une fois sur cette machine. */
  started: boolean
  /** Guide masqué par l'utilisateur, ou terminé. */
  dismissed: boolean
  /** Le suivi a été ouvert alors qu'une exécution existait. */
  monitorSeen: boolean
}

const load = (): Saved => {
  const base: Saved = { started: false, dismissed: false, monitorSeen: false }
  try {
    return { ...base, ...(JSON.parse(localStorage.getItem(KEY) ?? '{}') as Partial<Saved>) }
  } catch {
    return base
  }
}

interface OnboardingState extends Saved {
  patch: (p: Partial<Saved>) => void
  /** Réaffiche le guide depuis le début (palette de commandes). */
  reopen: () => void
}

/** Avancement du parcours de premier lancement, gardé sur cette machine. */
export const useOnboarding = create<OnboardingState>((set, get) => ({
  ...load(),
  patch: (p) => {
    const { started, dismissed, monitorSeen } = { ...get(), ...p }
    localStorage.setItem(KEY, JSON.stringify({ started, dismissed, monitorSeen }))
    set(p)
  },
  reopen: () => get().patch({ started: true, dismissed: false }),
}))
