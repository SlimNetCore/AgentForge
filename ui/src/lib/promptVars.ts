/**
 * Variables `{{…}}` des instructions d'un agent. Même liste que `VARIABLES` dans
 * `crates/forge-orchestrator/src/prompt.rs` : c'est le moteur qui les remplace à l'exécution.
 */
export interface PromptVar {
  name: string
  description: string
  /** Vrai : la variable se termine par un nom à compléter (`sortie:Nom`, `sortie.champ`). */
  open?: boolean
}

export const PROMPT_VARS: PromptVar[] = [
  { name: 'tache', description: 'Consigne de la tâche, sans les sorties des agents précédents' },
  { name: 'sortie', description: 'Sortie de l’agent précédent (ou la tâche s’il n’y en a pas)' },
  { name: 'sortie.', description: 'Champ du JSON rendu par l’agent précédent, ex. sortie.client.nom', open: true },
  { name: 'entree', description: 'Tout ce que l’agent reçoit : tâche et sorties précédentes' },
  { name: 'date', description: 'Date du jour de l’exécution (AAAA-MM-JJ)' },
  { name: 'heure', description: 'Heure de l’exécution (HH:MM)' },
  { name: 'agent', description: 'Nom de cet agent' },
  { name: 'role', description: 'Rôle de cet agent' },
  { name: 'modele', description: 'Modèle utilisé par cet agent' },
  { name: 'pipeline', description: 'Nom du pipeline en cours' },
]

const EXACT = new Set(['tache', 'tâche', 'task', 'sortie', 'output', 'entree', 'entrée', 'input', 'date', 'heure', 'agent', 'role', 'rôle', 'modele', 'modèle', 'model', 'pipeline'])

/** Vrai si le moteur sait remplacer cette variable. */
export function isKnownVar(key: string): boolean {
  const k = key.trim()
  if (EXACT.has(k)) return true
  return ['sortie:', 'sortie.', 'output.'].some((p) => k.startsWith(p) && k.slice(p.length).trim().length > 0)
}

/** Variables écrites dans le texte que le moteur ne connaît pas (fautes de frappe le plus souvent). */
export function unknownVars(text: string): string[] {
  const out = new Set<string>()
  for (const m of text.matchAll(/\{\{([^{}]*)\}\}/g)) if (!isKnownVar(m[1])) out.add(m[1].trim())
  return [...out]
}

/** Début de variable en cours de saisie juste avant le curseur : `{{` suivi de lettres, sans `}}`. */
export function openVarAt(text: string, caret: number): { start: number; query: string } | null {
  const before = text.slice(0, caret)
  const start = before.lastIndexOf('{{')
  if (start < 0) return null
  const query = before.slice(start + 2)
  if (/[}\n]/.test(query) || query.length > 40) return null
  return { start, query: query.trimStart() }
}
