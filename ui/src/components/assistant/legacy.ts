import { api, type AssistantSession } from '@/lib/api'
import type { LlmProvider } from '@/lib/types'

/** Clé de l'ancienne conversation, gardée dans le navigateur avant les sessions. */
const LEGACY_KEY = 'agentforge.assistant'
/** Réglages gardés dans le navigateur (le reste vit dans les sessions, côté serveur). */
export const PREFS_KEY = 'agentforge.assistant.prefs'

export interface Prefs {
  provider: LlmProvider
  model: string
  autoOpen: boolean
  /** Session ouverte lors de la dernière visite. */
  active: string | null
}

export function loadPrefs(): Prefs {
  try {
    return { provider: 'gemini', model: '', autoOpen: true, active: null, ...(JSON.parse(localStorage.getItem(PREFS_KEY) ?? '{}') as Partial<Prefs>) }
  } catch {
    return { provider: 'gemini', model: '', autoOpen: true, active: null }
  }
}

export function savePrefs(p: Prefs): void {
  localStorage.setItem(PREFS_KEY, JSON.stringify(p))
}

/**
 * Reprend l'ancienne conversation du navigateur comme première session. La clé n'est effacée qu'une fois la session
 * créée : un échec en cours de route laisse l'ancienne conversation intacte pour la prochaine tentative.
 */
let importing: Promise<AssistantSession | null> | null = null

/** Un seul import à la fois : le double montage de React en développement ne doit pas créer deux sessions. */
export function importLegacyConversation(): Promise<AssistantSession | null> {
  importing ??= doImport().finally(() => {
    importing = null
  })
  return importing
}

async function doImport(): Promise<AssistantSession | null> {
  let old: { provider?: LlmProvider; model?: string; turns?: { role: 'user' | 'assistant'; content: string; error?: boolean }[]; autoOpen?: boolean }
  try {
    old = JSON.parse(localStorage.getItem(LEGACY_KEY) ?? 'null') ?? {}
  } catch {
    return null
  }
  const turns = (old.turns ?? []).filter((t) => (t.role === 'user' || t.role === 'assistant') && t.content)
  const prefs = loadPrefs()
  if (turns.length === 0) {
    if (localStorage.getItem(LEGACY_KEY) !== null) localStorage.removeItem(LEGACY_KEY)
    return null
  }
  const provider = old.provider ?? prefs.provider
  const model = old.model ?? prefs.model
  const first = turns.find((t) => t.role === 'user')?.content ?? 'Ancienne conversation'
  const session = await api.assistantSessionImport(provider, model, first.slice(0, 60), turns.map((t) => ({ role: t.role, content: t.content, error: !!t.error })))
  savePrefs({ ...prefs, provider, model, autoOpen: old.autoOpen ?? prefs.autoOpen, active: session.id })
  localStorage.removeItem(LEGACY_KEY)
  return session
}
