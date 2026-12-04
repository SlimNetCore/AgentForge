/** « Compilation » d'un SKILL.md : erreurs de format et écarts aux bonnes pratiques, localisés dans le texte. */

import { parseSkill, slugify } from './skill'

export type Severity = 'error' | 'warning' | 'info'

/** Remplacement de texte qui corrige un problème. */
export interface Fix {
  label: string
  from: number
  to: number
  insert: string
}

export interface Problem {
  severity: Severity
  /** Identifiant stable de la règle. */
  rule: string
  message: string
  /** Position dans le fichier complet (frontmatter compris). */
  from: number
  to: number
  /** Numéro de ligne, à partir de 1. */
  line: number
  fix?: Fix
}

export interface Known {
  /** Outils disponibles dans cette installation ; vide = inconnu, pas de contrôle. */
  tools: string[]
  /** Noms des autres skills. */
  otherNames: string[]
}

interface Line {
  text: string
  from: number
  to: number
  n: number
}

const NL = String.fromCharCode(10)
const KEYS = ['name', 'description', 'allowed-tools']
const MAX_NAME = 64
const MAX_DESCRIPTION = 1024
const MAX_BODY_LINES = 500
const MAX_TOKENS = 4000
/** Au-delà, les répétitions d'une même règle sont tues : la liste doit rester lisible. */
const MAX_REPEAT = 5

const VAGUE = /(?<![\p{L}])(etc\.?|si possible|si nécessaire|si besoin|au besoin|éventuellement|de manière appropriée|comme il faut|au mieux)(?![\p{L}])/iu
const PLACEHOLDER = /(^|[\s:*])(…|\.\.\.)\s*$|(?<![\p{L}])(TODO|TBD|FIXME|à compléter|à définir)(?![\p{L}])/iu
const TRIGGER = /quand|lorsqu|à utiliser|a utiliser|dès qu|pour (toute?s?|les|chaque|un|une)|en cas d|si (l|un|une|le|la) |when|use (this|when|for)|whenever/i
const FIRST_PERSON = /^(je |j['’]|nous |i |i['’]m |we )/i

function splitLines(content: string): Line[] {
  const out: Line[] = []
  let from = content.charCodeAt(0) === 0xfeff ? 1 : 0
  let n = 1
  while (from <= content.length) {
    let end = content.indexOf(NL, from)
    if (end === -1) end = content.length
    const to = end > from && content.charCodeAt(end - 1) === 13 ? end - 1 : end
    out.push({ text: content.slice(from, to), from, to, n: n++ })
    from = end + 1
  }
  return out
}

/** Distance d'édition, pour reconnaître une clé mal orthographiée. */
function distance(a: string, b: string): number {
  let prev = Array.from({ length: b.length + 1 }, (_, i) => i)
  for (let i = 1; i <= a.length; i++) {
    const cur = [i]
    for (let j = 1; j <= b.length; j++) cur[j] = Math.min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1))
    prev = cur
  }
  return prev[b.length]
}

/** Analyse le skill et renvoie ses problèmes, dans l'ordre du texte. Aucun problème = tableau vide. */
export function compileSkill(content: string, known: Known): Problem[] {
  const out: Problem[] = []
  const lines = splitLines(content)
  const counts = new Map<string, number>()
  const add = (severity: Severity, rule: string, message: string, at: { from: number; to: number; n: number }, fix?: Fix) => {
    const seen = (counts.get(rule) ?? 0) + 1
    counts.set(rule, seen)
    if (seen > MAX_REPEAT) return
    out.push({ severity, rule, message, from: at.from, to: Math.max(at.to, at.from), line: at.n, fix })
  }
  const done = () => out.sort((a, b) => a.from - b.from || a.to - b.to)

  // ------------------------------------------------------------ frontmatter
  const open = lines.findIndex((l) => l.text.trim() !== '')
  if (open === -1) {
    add('error', 'empty', 'Le fichier est vide.', lines[0])
    return done()
  }
  if (lines[open].text.trim() !== '---') {
    add('error', 'frontmatter-missing', 'Frontmatter absent : le fichier doit commencer par un bloc --- … --- contenant « name » et « description ».', lines[open], {
      label: 'Ajouter le frontmatter',
      from: lines[0].from,
      to: lines[0].from,
      insert: ['---', 'name: mon-skill', 'description: "Ce que fait ce skill, et quand l’utiliser."', '---', '', ''].join(NL),
    })
    return done()
  }
  const close = lines.findIndex((l, i) => i > open && l.text.trim() === '---')
  if (close === -1) {
    add('error', 'frontmatter-open', 'Frontmatter non fermé : ajoutez une ligne « --- » après les champs.', lines[open])
    return done()
  }

  interface Field {
    line: Line
    /** Valeur brute sur la ligne de la clé, et sa position. */
    value: string
    from: number
    to: number
  }
  const fields = new Map<string, Field>()
  const tools: { name: string; from: number; to: number; n: number }[] = []
  let lastToolLine: Line | null = null
  let current: string | null = null
  for (let i = open + 1; i < close; i++) {
    const l = lines[i]
    if (!l.text.trim() || l.text.trimStart().startsWith('#')) continue
    const indent = /^\s*/.exec(l.text)?.[0] ?? ''
    if (indent.includes('\t')) {
      add('error', 'yaml-tab', 'Tabulation dans le frontmatter : YAML n’accepte que des espaces pour l’indentation.', l, { label: 'Remplacer par des espaces', from: l.from, to: l.from + indent.length, insert: indent.replace(/\t/g, '  ') })
      continue
    }
    const kv = /^([A-Za-z_][\w-]*)(\s*):(\s*)(.*)$/.exec(l.text)
    if (kv) {
      const [, key, , gap, raw] = kv
      current = key
      const value = raw.trim()
      const from = l.to - raw.length
      const to = from + raw.trimEnd().length
      if (fields.has(key)) {
        add('error', 'yaml-duplicate', `Clé « ${key} » en double : une seule valeur est gardée, l’autre est perdue.`, { from: l.from, to: l.from + key.length, n: l.n })
        continue
      }
      fields.set(key, { line: l, value, from, to })
      if (value && gap === '') {
        add('error', 'yaml-space', `Il manque un espace après « ${key}: » : sans lui, la ligne n’est pas lue comme un champ.`, l, { label: 'Ajouter l’espace', from, to: from, insert: ' ' })
        continue
      }
      if (!KEYS.includes(key)) {
        const near = KEYS.find((k) => distance(k, key.toLowerCase()) <= 2)
        if (near && !fields.has(near)) add('warning', 'yaml-typo', `Clé « ${key} » inconnue : vouliez-vous écrire « ${near} » ?`, { from: l.from, to: l.from + key.length, n: l.n }, { label: `Renommer en « ${near} »`, from: l.from, to: l.from + key.length, insert: near })
        continue
      }
      if (key === 'allowed-tools') {
        const re = /[^\s,[\]"']+/g
        for (let m = re.exec(raw); m; m = re.exec(raw)) tools.push({ name: m[0], from: from + m.index, to: from + m.index + m[0].length, n: l.n })
        lastToolLine = null
        continue
      }
      // name / description : une valeur mal citée fait échouer la lecture du fichier entier.
      const at = { from, to, n: l.n }
      const quote = value[0]
      if (quote === '"' || quote === "'") {
        if (value.length < 2 || !value.endsWith(quote)) add('error', 'yaml-quote', `Guillemet non fermé dans « ${key} ».`, at, { label: 'Fermer le guillemet', from: to, to, insert: quote })
      } else if (/^[|>][+-]?$/.test(value)) {
        // Bloc de texte sur les lignes suivantes : valide.
      } else if (/:\s|:$|\s#/.test(value) || /^[[{*&!%@`]/.test(value)) {
        add('error', 'yaml-unquoted', `La valeur de « ${key} » contient un caractère réservé (« : », « # » ou un symbole en tête) : mettez-la entre guillemets, sinon le skill est illisible.`, at, { label: 'Mettre entre guillemets', from, to, insert: JSON.stringify(value) })
      }
      continue
    }
    const item = /^(\s*)-\s+(.*)$/.exec(l.text)
    if (item && current) {
      if (current === 'allowed-tools') {
        const name = item[2].trim().replace(/^["']|["']$/g, '')
        const from = l.from + l.text.indexOf(item[2])
        if (name) tools.push({ name, from, to: from + item[2].trimEnd().length, n: l.n })
        lastToolLine = l
      }
      continue
    }
    if (indent && current) continue
    add('error', 'yaml-line', 'Ligne illisible dans le frontmatter : attendu « clé: valeur » ou un élément de liste « - valeur ».', l)
  }

  const doc = parseSkill(content)
  const head = lines[open]

  // name
  const nameField = fields.get('name')
  const name = doc?.name.trim() ?? ''
  if (!nameField || !name) {
    const at = nameField ? { from: nameField.line.from, to: nameField.line.to, n: nameField.line.n } : head
    add('error', 'name-missing', 'Le champ « name » est obligatoire.', at, nameField ? undefined : { label: 'Ajouter « name »', from: head.to, to: head.to, insert: `${NL}name: mon-skill` })
  } else {
    const at = { from: nameField.from, to: nameField.to, n: nameField.line.n }
    const slug = slugify(name)
    if (name.length > MAX_NAME) add('error', 'name-long', `Nom trop long (${name.length} caractères, maximum ${MAX_NAME}).`, at)
    if (slug && name !== slug) add('warning', 'name-format', `Nom à écrire en minuscules, chiffres et tirets (« ${slug} ») : c’est le format attendu par les autres outils à l’export.`, at, { label: `Renommer en « ${slug} »`, from: nameField.from, to: nameField.to, insert: slug })
    if (/anthropic|claude/i.test(name)) add('warning', 'name-reserved', 'Le nom contient un mot réservé (« claude » ou « anthropic ») : il sera refusé à l’export vers Claude.', at)
    if (name === 'mon-skill') add('warning', 'name-placeholder', 'Nom du modèle de départ : donnez au skill un nom qui dit ce qu’il fait.', at)
    if (known.otherNames.some((n) => n.toLowerCase() === name.toLowerCase())) add('warning', 'name-duplicate', 'Un autre skill porte déjà ce nom : l’agent ne saura pas lequel appliquer.', at)
  }

  // description
  const descField = fields.get('description')
  const description = doc?.description.trim() ?? ''
  if (!descField || !description) {
    const at = descField ? { from: descField.line.from, to: descField.line.to, n: descField.line.n } : head
    const after = nameField?.line ?? head
    add('error', 'description-missing', 'Le champ « description » est obligatoire : c’est lui qui dit à l’agent quand appliquer ce skill.', at, descField ? undefined : { label: 'Ajouter « description »', from: after.to, to: after.to, insert: `${NL}description: "Ce que fait ce skill, et quand l’utiliser."` })
  } else {
    const at = { from: descField.from, to: Math.max(descField.to, descField.from + 1), n: descField.line.n }
    if (description.length > MAX_DESCRIPTION) add('error', 'description-long', `Description trop longue (${description.length} caractères, maximum ${MAX_DESCRIPTION}).`, at)
    else if (description.length > 400) add('warning', 'description-verbose', `Description longue (${description.length} caractères) : gardez l’essentiel ici, le détail va dans les instructions.`, at)
    if (description.length < 25) add('warning', 'description-short', 'Description très courte : dites ce que fait le skill et dans quel cas l’appliquer.', at)
    else if (!TRIGGER.test(description)) add('info', 'description-trigger', 'La description ne dit pas quand appliquer le skill. Ajoutez le déclencheur, par exemple « À utiliser pour toute demande de… ».', at)
    if (FIRST_PERSON.test(description)) add('warning', 'description-person', 'Description à la première personne : écrivez-la à la troisième (« Relit un changement… »), elle est lue comme une fiche par l’agent.', at)
    if (/<[^>]+>/.test(description)) add('warning', 'description-markup', 'La description contient des balises : gardez du texte simple.', at)
    if (description.startsWith('Ce que fait')) add('warning', 'description-placeholder', 'Description du modèle de départ : remplacez-la par celle de votre skill.', at)
  }

  // allowed-tools
  const declared = new Set<string>()
  for (const t of tools) {
    if (declared.has(t.name)) add('warning', 'tool-duplicate', `Outil « ${t.name} » déclaré deux fois.`, t)
    else if (known.tools.length > 0 && !known.tools.includes(t.name)) add('warning', 'tool-unknown', `Outil « ${t.name} » inconnu ici : il n’existe pas ou son connecteur n’est pas configuré.`, t)
    declared.add(t.name)
  }

  // ------------------------------------------------------------ instructions
  const body = lines.slice(close + 1)
  const first = body.find((l) => l.text.trim() !== '')
  if (!first) {
    add('error', 'body-empty', 'Les instructions sont vides : le skill ne dit rien à l’agent.', lines[close])
    return done()
  }

  interface Heading {
    line: Line
    level: number
    title: string
    /** Vrai dès qu'une ligne de contenu suit le titre. */
    filled: boolean
  }
  const headings: Heading[] = []
  let fence: { marker: string; line: Line } | null = null
  let hasList = false
  const numbering = new Map<number, number>()
  for (const l of body) {
    const fm = /^\s*(`{3,}|~{3,})/.exec(l.text)
    if (fence) {
      if (fm && fm[1][0] === fence.marker[0] && fm[1].length >= fence.marker.length && l.text.trim() === fm[1]) fence = null
      continue
    }
    if (fm) {
      fence = { marker: fm[1], line: l }
      for (const h of headings) h.filled = true
      continue
    }
    const text = l.text.trim()
    if (!text) continue

    const glued = /^(#{1,6})[^#\s]/.exec(l.text)
    if (glued) add('warning', 'heading-space', 'Il manque un espace après « # » : la ligne n’est pas lue comme un titre.', l, { label: 'Ajouter l’espace', from: l.from + glued[1].length, to: l.from + glued[1].length, insert: ' ' })
    const h = /^(#{1,6})\s+(.*\S)\s*$/.exec(l.text)
    if (h) {
      const level = h[1].length
      const prev = headings[headings.length - 1]
      if (prev && !prev.filled && level <= prev.level) add('warning', 'section-empty', `Section « ${prev.title} » vide : complétez-la ou supprimez le titre.`, prev.line)
      if (prev && level > prev.level + 1) add('info', 'heading-jump', `Niveau de titre sauté (de ${'#'.repeat(prev.level)} à ${h[1]}) : la structure devient ambiguë.`, l)
      if (headings.some((x) => x.title.toLowerCase() === h[2].toLowerCase())) add('warning', 'heading-duplicate', `Titre « ${h[2]} » en double : fusionnez les deux sections.`, l)
      if (prev) prev.filled = true
      headings.push({ line: l, level, title: h[2], filled: false })
      numbering.clear()
      continue
    }
    for (const x of headings) x.filled = true

    const num = /^(\s*)(\d+)\.\s/.exec(l.text)
    if (num) {
      hasList = true
      const indent = num[1].length
      const n = Number(num[2])
      const last = numbering.get(indent)
      if (last !== undefined && n !== last + 1 && n !== 1) {
        const from = l.from + indent
        add('info', 'list-numbering', `Numérotation interrompue : étape ${last + 1} attendue.`, { from, to: from + num[2].length, n: l.n }, { label: `Renuméroter en ${last + 1}`, from, to: from + num[2].length, insert: String(last + 1) })
        numbering.set(indent, last + 1)
      } else numbering.set(indent, n)
    } else if (/^\s*[-*+]\s/.test(l.text)) hasList = true
    else if (!/^\s/.test(l.text)) numbering.clear()

    const ph = PLACEHOLDER.exec(l.text)
    if (ph) add('warning', 'placeholder', 'Texte à compléter : l’agent lirait ce passage tel quel.', l)
    const vague = VAGUE.exec(l.text)
    if (vague) add('info', 'vague', `« ${vague[1]} » est vague : l’agent ne sait ni quand ni comment l’appliquer. Précisez la condition ou le critère.`, { from: l.from + vague.index, to: l.from + vague.index + vague[1].length, n: l.n })
    if (text.length > 500 && !num && !/^\s*[-*+>|]/.test(l.text)) add('info', 'paragraph-long', 'Paragraphe long : des étapes numérotées sont suivies plus fidèlement qu’un bloc de texte.', l)

    if (declared.size > 0) {
      const re = /`([a-z][a-z0-9_]+)`/g
      for (let m = re.exec(l.text); m; m = re.exec(l.text)) {
        if (!known.tools.includes(m[1]) || declared.has(m[1])) continue
        const from = l.from + m.index + 1
        add('warning', 'tool-undeclared', `Les instructions citent l’outil « ${m[1]} », absent de « allowed-tools » : l’agent ne pourra pas l’appeler.`, { from, to: from + m[1].length, n: l.n }, lastToolLine ? { label: 'L’ajouter aux outils autorisés', from: lastToolLine.to, to: lastToolLine.to, insert: `${NL}  - ${m[1]}` } : undefined)
      }
    }
  }
  if (fence) {
    add('error', 'fence-open', 'Bloc de code non fermé : toute la suite du skill est lue comme du code.', fence.line, { label: 'Fermer le bloc', from: content.length, to: content.length, insert: `${content.endsWith(NL) ? '' : NL}${fence.marker}${NL}` })
  }
  const last = headings[headings.length - 1]
  if (last && !last.filled) add('warning', 'section-empty', `Section « ${last.title} » vide : complétez-la ou supprimez le titre.`, last.line)
  if (headings.length === 0) add('warning', 'no-heading', 'Aucun titre : structurez les instructions en sections (étapes, contraintes, exemple).', first)
  if (!hasList) add('warning', 'no-list', 'Aucune liste : des étapes numérotées sont plus fiables qu’un paragraphe.', first)
  if (body.length > MAX_BODY_LINES) add('warning', 'body-long', `Instructions très longues (${body.length} lignes, ${MAX_BODY_LINES} conseillées au plus) : l’agent retient mieux un skill court.`, first)
  const tokens = Math.round(content.length / 4)
  if (tokens > MAX_TOKENS) add('warning', 'tokens', `Skill volumineux : environ ${tokens} jetons ajoutés à chaque exécution des agents qui l’utilisent.`, first)

  return done()
}

/** Applique des corrections au texte, de la fin vers le début ; celles qui se chevauchent sont laissées pour la passe suivante. */
export function applyFixes(content: string, fixes: Fix[]): string {
  let out = content
  let limit = Infinity
  for (const f of [...fixes].sort((a, b) => b.from - a.from)) {
    if (f.to > limit) continue
    out = out.slice(0, f.from) + f.insert + out.slice(f.to)
    limit = f.from
  }
  return out
}
