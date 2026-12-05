import type { Agent } from '@/lib/types'

/** Identifiant de l'orchestrateur virtuel du mode harnais (celui que le moteur déclare dans ses événements). */
export const ORCHESTRATOR_ID = 'platform-orchestrator'

/** Nœud « Orchestrateur » affiché dans le Studio pendant une exécution en mode harnais. */
export const orchestratorAgent = (base?: Agent): Agent => ({
  id: ORCHESTRATOR_ID,
  name: 'Orchestrateur AgentForge',
  role: 'Pilote l’équipe : délègue, vérifie, conclut',
  system_prompt: '',
  provider: base?.provider ?? 'anthropic',
  model: base?.model ?? '',
  temperature: 0.2,
  max_iterations: 200,
  pos_x: 0,
  pos_y: 0,
  created_at: '',
  updated_at: '',
})
