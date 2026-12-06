/** Champs tenus par le serveur ou par le canevas : jamais « à moi », ils suivent toujours la version reçue. */
const SERVER_FIELDS = new Set(['version', 'updated_at', 'created_at', 'pos_x', 'pos_y'])

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b)

/**
 * Fusion champ par champ d'un brouillon avec la version qu'une autre personne vient d'enregistrer.
 * `base` : ce que j'avais ouvert ; `mine` : mon brouillon ; `theirs` : la version reçue.
 * Un champ que je n'ai pas touché suit `theirs` ; un champ que j'ai modifié reste le mien. S'il a aussi changé
 * de l'autre côté (pour une autre valeur), il est listé dans `conflicts` : rien n'est perdu sans être montré.
 */
export function mergeFields<T extends object>(base: T, mine: T, theirs: T): { merged: T; conflicts: (keyof T)[] } {
  const merged = { ...theirs }
  const conflicts: (keyof T)[] = []
  for (const key of Object.keys(mine) as (keyof T)[]) {
    if (SERVER_FIELDS.has(key as string) || same(mine[key], base[key])) continue
    merged[key] = mine[key]
    if (!same(theirs[key], base[key]) && !same(theirs[key], mine[key])) conflicts.push(key)
  }
  return { merged, conflicts }
}

/**
 * Relecture d'une liste : les éléments inchangés gardent leur objet d'avant (même identité), et si rien n'a bougé
 * la liste elle-même est renvoyée telle quelle. Les composants qui réinitialisent leur saisie quand leur objet
 * change ne s'en trouvent pas touchés par l'activité d'un collègue sur autre chose.
 */
export function keepSame<T>(prev: T, next: T): T {
  if (!Array.isArray(prev) || !Array.isArray(next)) return next
  const byId = new Map<unknown, unknown>(prev.map((p) => [(p as { id?: unknown })?.id, p]))
  const kept = next.map((n) => {
    const old = byId.get((n as { id?: unknown })?.id)
    return old !== undefined && same(old, n) ? old : n
  })
  return (kept.length === prev.length && kept.every((k, i) => k === prev[i]) ? prev : kept) as T
}
