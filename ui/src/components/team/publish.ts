// Publication d'un pipeline local vers un espace d'équipe : adresse saisie et résumé affiché.

export interface PublishReport {
  agents_created: string[]
  skills_created: string[]
  pipelines_created: string[]
  warnings: string[]
}

/** Adresse d'espace saisie à la main : protocole par défaut, sans barre finale. */
export function spaceAddress(input: string): string {
  const t = input.trim().replace(/\/+$/, '')
  return /^https?:\/\//.test(t) ? t : `https://${t}`
}

const plural = (n: number, one: string, many: string) => `${n} ${n > 1 ? many : one}`

/** Ce que la publication a créé, en une phrase, suivie de ce qu'il reste à faire. */
export function publishSummary(r: PublishReport): string[] {
  const made = [r.agents_created.length > 0 && plural(r.agents_created.length, 'agent créé', 'agents créés'), r.skills_created.length > 0 && plural(r.skills_created.length, 'compétence créée', 'compétences créées')].filter(Boolean)
  const title = r.pipelines_created[0] ? `« ${r.pipelines_created[0]} » est publié` : 'Le pipeline est publié'
  const head = made.length > 0 ? `${title} : ${made.join(', ')}.` : `${title}.`
  return [head, 'Les clés API ne sont pas transférées : saisissez-les dans les Paramètres de l’espace.', ...r.warnings]
}
