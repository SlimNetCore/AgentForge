import { create } from 'zustand'

export type Theme = 'dark' | 'light'
export type Density = 'comfortable' | 'compact'

const THEME_KEY = 'agentforge.theme'
const DENSITY_KEY = 'agentforge.density'

const apply = (theme: Theme, density: Density) => {
  const root = document.documentElement
  root.classList.toggle('dark', theme === 'dark')
  root.classList.toggle('compact', density === 'compact')
  root.style.colorScheme = theme
}

/** Panneaux repliables : menu principal, liste des agents et inspecteur du Studio. */
export type Panel = 'nav' | 'studioLeft' | 'studioRight'
const PANELS_KEY = 'agentforge.panels'

const initialPanels = (): Record<Panel, boolean> => {
  const base = { nav: false, studioLeft: false, studioRight: false }
  try {
    return { ...base, ...(JSON.parse(localStorage.getItem(PANELS_KEY) ?? '{}') as Partial<Record<Panel, boolean>>) }
  } catch {
    return base
  }
}

interface PrefsState {
  theme: Theme
  density: Density
  /** Vrai = panneau réduit. */
  collapsed: Record<Panel, boolean>
  togglePanel: (p: Panel) => void
  setTheme: (t: Theme) => void
  setDensity: (d: Density) => void
}

const initialTheme: Theme = localStorage.getItem(THEME_KEY) === 'light' ? 'light' : 'dark'
const initialDensity: Density = localStorage.getItem(DENSITY_KEY) === 'compact' ? 'compact' : 'comfortable'
apply(initialTheme, initialDensity)

/** Préférences d'affichage, gardées sur cette machine. */
export const usePrefs = create<PrefsState>((set, get) => ({
  theme: initialTheme,
  density: initialDensity,
  collapsed: initialPanels(),
  togglePanel: (p) => {
    const collapsed = { ...get().collapsed, [p]: !get().collapsed[p] }
    localStorage.setItem(PANELS_KEY, JSON.stringify(collapsed))
    set({ collapsed })
  },
  setTheme: (theme) => {
    localStorage.setItem(THEME_KEY, theme)
    apply(theme, get().density)
    set({ theme })
  },
  setDensity: (density) => {
    localStorage.setItem(DENSITY_KEY, density)
    apply(get().theme, density)
    set({ density })
  },
}))

// ---------------------------------------------------------------- messages éphémères

export interface Toast {
  id: number
  kind: 'success' | 'error' | 'info'
  title: string
  detail?: string
  /** Action proposée dans le message (ex. ouvrir le suivi). */
  action?: { label: string; run: () => void }
}

interface ToastState {
  toasts: Toast[]
  push: (t: Omit<Toast, 'id'>) => void
  dismiss: (id: number) => void
}

let nextId = 1

export const useToasts = create<ToastState>((set, get) => ({
  toasts: [],
  push: (t) => {
    const id = nextId++
    set({ toasts: [...get().toasts, { ...t, id }].slice(-4) })
    // Les erreurs restent plus longtemps : elles demandent en général une action.
    window.setTimeout(() => get().dismiss(id), t.kind === 'error' ? 12000 : 6000)
  },
  dismiss: (id) => set({ toasts: get().toasts.filter((t) => t.id !== id) }),
}))

export const toast = (t: Omit<Toast, 'id'>) => useToasts.getState().push(t)
