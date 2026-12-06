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
