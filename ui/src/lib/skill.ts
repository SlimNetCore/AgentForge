/** Lecture / écriture du manifeste SKILL.md (frontmatter YAML + instructions Markdown). */

export interface SkillDoc {
  name: string
  description: string
  /** Outils autorisés ; vide = aucune restriction. */
  tools: string[]
  /** Lignes de frontmatter non gérées par le formulaire, conservées telles quelles. */
  extra: string[]
  body: string
}

const NL = String.fromCharCode(10)
const FRONTMATTER = new RegExp('^\\s*---\\r?\\n([\\s\\S]*?)\\r?\\n---[ \\t]*\\r?\\n?([\\s\\S]*)$')
const LINE_BREAK = new RegExp('\\r?\\n')
const ACCENTS = new RegExp('[\\u0300-\\u036f]', 'g')

const unquote = (v: string): string => {
  const t = v.trim()
  if (t.startsWith('"') && t.endsWith('"')) {
    try {
      return JSON.parse(t) as string
    } catch {
      return t.slice(1, -1)
    }
  }
  if (t.startsWith("'") && t.endsWith("'")) return t.slice(1, -1).replace(/''/g, "'")
  return t
}

const splitTools = (v: string): string[] =>
  v
    .replace(/^\[|\]$/g, '')
    .split(/[\s,]+/)
    .map((x) => unquote(x))
    .filter(Boolean)

/** Analyse un SKILL.md ; `null` s'il n'a pas de frontmatter. */
export function parseSkill(content: string): SkillDoc | null {
  const m = FRONTMATTER.exec(content.charCodeAt(0) === 0xfeff ? content.slice(1) : content)
  if (!m) return null
  const doc: SkillDoc = { name: '', description: '', tools: [], extra: [], body: m[2].replace(/^\s+/, '') }
  const lines = m[1].split(LINE_BREAK)
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]
    const kv = /^([A-Za-z_-]+):\s*(.*)$/.exec(line)
    if (!kv) {
      if (line.trim()) doc.extra.push(line)
      continue
    }
    const [, key, value] = kv
    if (key === 'name') doc.name = unquote(value)
    else if (key === 'description') doc.description = unquote(value)
    else if (key === 'allowed-tools') {
      if (value.trim()) doc.tools = splitTools(value)
      // Liste YAML sur les lignes suivantes : « - outil ».
      while (i + 1 < lines.length && /^\s*-\s+/.test(lines[i + 1])) doc.tools.push(unquote(lines[++i].replace(/^\s*-\s+/, '')))
    } else {
      doc.extra.push(line)
      // Valeur sur plusieurs lignes (liste ou bloc indenté) : gardée avec sa clé.
      while (i + 1 < lines.length && /^\s+\S/.test(lines[i + 1])) doc.extra.push(lines[++i])
    }
  }
  return doc
}

/** Régénère le SKILL.md. Les chaînes sont entre guillemets JSON, valides en YAML. */
export function serializeSkill(doc: SkillDoc): string {
  const fm = [`name: ${doc.name.trim()}`, `description: ${JSON.stringify(doc.description.trim())}`]
  if (doc.tools.length > 0) fm.push('allowed-tools:', ...doc.tools.map((t) => `  - ${t}`))
  fm.push(...doc.extra)
  return ['---', ...fm, '---', '', doc.body.trim(), ''].join(NL)
}

/** `Revue de Code !` -> `revue-de-code` */
export const slugify = (s: string): string =>
  s
    .normalize('NFD')
    .replace(ACCENTS, '')
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, '-')
    .replace(/^-+|-+$/g, '')

export interface Check {
  level: 'error' | 'warning' | 'ok'
  text: string
}

/** Contrôles de qualité d'un skill : erreurs bloquantes et conseils. */
export function checkSkill(content: string, known: { tools: string[]; otherNames: string[] }): Check[] {
  const doc = parseSkill(content)
  if (!doc) return [{ level: 'error', text: 'Frontmatter absent : le fichier doit commencer par un bloc --- … ---.' }]
  const out: Check[] = []
  if (!doc.name.trim()) out.push({ level: 'error', text: 'Le nom est obligatoire.' })
  else if (doc.name !== slugify(doc.name)) out.push({ level: 'warning', text: `Nom conseillé : « ${slugify(doc.name)} » (minuscules, chiffres et tirets), pour l’export vers d’autres outils.` })
  if (known.otherNames.some((n) => n.toLowerCase() === doc.name.trim().toLowerCase())) out.push({ level: 'warning', text: 'Un autre skill porte déjà ce nom.' })

  const d = doc.description.trim()
  if (!d) out.push({ level: 'error', text: 'La description est obligatoire : c’est elle qui dit à l’agent quand utiliser ce skill.' })
  else if (d.length < 25) out.push({ level: 'warning', text: 'Description très courte : précisez ce que fait le skill et dans quel cas l’appliquer.' })
  else if (d.length > 400) out.push({ level: 'warning', text: 'Description longue (plus de 400 caractères) : gardez l’essentiel, le détail va dans les instructions.' })

  const body = doc.body.trim()
  if (!body) out.push({ level: 'error', text: 'Les instructions sont vides.' })
  else {
    if (!/^#{1,3}\s/m.test(body)) out.push({ level: 'warning', text: 'Aucun titre : structurez les instructions (étapes, contraintes, exemples).' })
    if (!/^\s*(\d+\.|[-*])\s/m.test(body)) out.push({ level: 'warning', text: 'Aucune liste : des étapes numérotées sont plus fiables qu’un paragraphe.' })
    const tokens = Math.round(content.length / 4)
    if (tokens > 4000) out.push({ level: 'warning', text: `Skill volumineux (environ ${tokens} jetons ajoutés à chaque exécution des agents qui l’utilisent).` })
  }
  const unknown = known.tools.length > 0 ? doc.tools.filter((t) => !known.tools.includes(t)) : []
  if (unknown.length > 0) out.push({ level: 'warning', text: `Outils inconnus ici : ${unknown.join(', ')} (non disponibles ou connecteur non configuré).` })
  if (out.length === 0) out.push({ level: 'ok', text: 'Aucun problème détecté.' })
  return out
}

const starter = (name: string, description: string, tools: string[], body: string[]): string => serializeSkill({ name, description, tools, extra: [], body: body.join(NL) })

export const SKILL_STARTERS: { id: string; label: string; content: string }[] = [
  {
    id: 'blank',
    label: 'Vierge',
    content: starter('mon-skill', "Ce que fait cette compétence et dans quel cas l'appliquer.", [], ["# Quand l'utiliser", '- …', '', '# Étapes', '1. …', '2. …', '', '# Contraintes', '- …']),
  },
  {
    id: 'review',
    label: 'Revue de code',
    content: starter(
      'revue-de-code',
      'Relit un changement de code et rend des constats précis, classés par gravité. À utiliser pour toute demande de revue.',
      ['fs_read', 'fs_list'],
      [
        '# Étapes',
        '1. Lire la demande et identifier les fichiers concernés.',
        '2. Lire chaque fichier modifié en entier avant de juger.',
        "3. Chercher, dans l'ordre : erreurs de logique, cas limites, sécurité, tests manquants, lisibilité.",
        '',
        '# Format de la réponse',
        'Pour chaque constat : fichier et ligne, problème, correctif proposé, gravité (bloquant, important, mineur).',
        '',
        '# Contraintes',
        '- Ne signale que ce que tu as vérifié dans le code.',
        '- Pas de remarque de style sans conséquence.',
      ],
    ),
  },
  {
    id: 'writing',
    label: 'Rédaction',
    content: starter('redaction-claire', 'Rédige un texte clair et complet pour un public donné. À utiliser pour toute production écrite (article, histoire, documentation).', [], [
      "# Avant d'écrire",
      '1. Identifier le public, le ton et la longueur attendus.',
      '2. Faire un plan en quelques points.',
      '',
      '# Rédaction',
      '1. Écrire le texte COMPLET, section par section, sans renvoyer à plus tard.',
      '2. Phrases courtes, un seul message par paragraphe.',
      '3. Titres en Markdown (## pour les sections).',
      '',
      '# Avant de rendre',
      '- Relire : aucune section annoncée ne doit manquer.',
    ]),
  },
  {
    id: 'proofreading',
    label: 'Correction',
    content: starter('correction-francais', "Corrige l'orthographe, la grammaire et la ponctuation d'un texte français sans en changer le sens ni le style.", [], [
      '# Étapes',
      '1. Lire le texte en entier.',
      '2. Corriger orthographe, accords, conjugaison, ponctuation et typographie française.',
      '3. Rendre le texte INTÉGRAL corrigé, structure Markdown intacte.',
      '',
      '# Contraintes',
      '- Ne pas réécrire, résumer ni commenter.',
      "- En cas de doute sur le sens voulu, garder la formulation de l'auteur.",
    ]),
  },
  {
    id: 'ticket',
    label: 'Analyse de ticket',
    content: starter("analyse-de-ticket", "Transforme une demande ou un ticket en spécification courte avec critères d'acceptation vérifiables.", ['issue_get', 'issue_search', 'fs_read', 'fs_list'], [
      '# Étapes',
      '1. Lire le ticket et le contexte du projet.',
      '2. Reformuler le besoin en une phrase.',
      "3. Lister les critères d'acceptation, numérotés et vérifiables.",
      '4. Lister les cas limites et les points à clarifier.',
      '',
      '# Contraintes',
      '- Pas de code.',
      '- Une hypothèse non confirmée est signalée comme telle.',
    ]),
  },
]
