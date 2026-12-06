/** Résultat d'un cas du jeu de tests. */
export interface CaseResult {
  /** Identifiant du cas (absent des campagnes enregistrées avant le suivi par version). */
  case_id?: string
  case: string
  status: 'succeeded' | 'failed' | 'cancelled' | 'timeout'
  /** Note sur 10 ; `null` si rien ne permettait de noter. */
  score: number | null
  detail: string
  /** Exécution qui a produit ce résultat. */
  task_id?: string
}

/** Une campagne : tous les cas rejoués sur une version du pipeline. */
export interface EvalRun {
  at: string
  average: number | null
  results: CaseResult[]
  /** Version du pipeline évaluée. */
  version?: { id: string; number: number; label: string }
}

export type Trend = 'regression' | 'improvement' | 'same' | 'new'

/** Écart de note à partir duquel un cas a « bougé » : en dessous, c'est le bruit normal d'un modèle. */
export const NOISE = 1

const keyOf = (r: CaseResult) => r.case_id ?? r.case

/** Évolution de chaque cas entre une campagne de référence et une campagne plus récente. */
export function compareRuns(current: EvalRun, baseline: EvalRun | undefined): { result: CaseResult; before: CaseResult | undefined; trend: Trend; delta: number }[] {
  const old = new Map((baseline?.results ?? []).map((r) => [keyOf(r), r]))
  return current.results.map((result) => {
    const before = old.get(keyOf(result))
    if (!before) return { result, before, trend: 'new' as const, delta: 0 }
    // Sans note d'un côté ou de l'autre, il n'y a pas d'écart à mesurer : seul le statut compte.
    const delta = result.score === null || before.score === null ? 0 : result.score - before.score
    // Un cas qui réussissait et échoue est une régression même si rien ne le notait.
    const broke = before.status === 'succeeded' && result.status !== 'succeeded'
    const fixed = before.status !== 'succeeded' && result.status === 'succeeded'
    const trend: Trend = broke || delta <= -NOISE ? 'regression' : fixed || delta >= NOISE ? 'improvement' : 'same'
    return { result, before, trend, delta }
  })
}

export const versionTag = (run: Pick<EvalRun, 'version'>) => (run.version ? `v${run.version.number}${run.version.label ? ` · ${run.version.label}` : ''}` : 'version inconnue')

/** Dernière campagne de chaque version, par identifiant de version. */
export function latestByVersion(runs: EvalRun[]): Record<string, EvalRun> {
  const out: Record<string, EvalRun> = {}
  for (const r of runs) if (r.version && !out[r.version.id]) out[r.version.id] = r
  return out
}
