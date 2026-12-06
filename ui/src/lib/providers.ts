import { isTeam } from '@/stores/session'

/** Fournisseurs LLM proposés partout dans l'interface (un seul endroit à tenir à jour). */
const ALL_PROVIDERS = [
  { value: 'gemini' as const, label: 'Google Gemini' },
  { value: 'claude_code' as const, label: 'Claude Code (abonnement Max/Pro)' },
  { value: 'anthropic' as const, label: 'Anthropic' },
  { value: 'openai' as const, label: 'OpenAI' },
  { value: 'ollama' as const, label: 'Ollama (local)' },
]

/**
 * Pour les agents de pipeline : en équipe, « Claude Code (abonnement) » reste proposé, car l'exécution passe par
 * l'application du membre qui la lance (relais).
 */
export const PROVIDERS = ALL_PROVIDERS

/**
 * Pour tout ce que le serveur exécute lui-même (Assistant, banc d'essai, juge d'évaluation, chat) : en équipe,
 * le serveur n'a pas d'abonnement personnel à utiliser, donc « Claude Code » n'y est pas proposé.
 */
export const SERVER_PROVIDERS = ALL_PROVIDERS.filter((p) => !(isTeam() && p.value === 'claude_code'))

/** Nom de modèle affiché : sans le préfixe « models/ » que Gemini ajoute à chaque identifiant. */
export const modelLabel = (m: string) => (m.startsWith('models/') ? m.slice(7) : m)
