/** Assistance à la saisie d'un skill dans CodeMirror : problèmes soulignés dans le texte et suggestions. */

import { autocompletion, snippetCompletion, type Completion, type CompletionContext, type CompletionResult } from '@codemirror/autocomplete'
import { lintGutter, linter, type Diagnostic } from '@codemirror/lint'
import type { Extension, Text } from '@codemirror/state'
import type { EditorView } from '@codemirror/view'

import type { Problem } from './skillLint'

export interface AssistSource {
  /** Problèmes du fichier complet. */
  problems: Problem[]
  /** Position, dans le fichier complet, du début du texte affiché par l'éditeur (0 pour la source). */
  offset: number
  tools: { name: string; description: string }[]
  /** Applique la correction d'un problème. */
  fix: (p: Problem) => void
}

const NL = String.fromCharCode(10)

/** Sections conseillées d'un skill ; `${n:…}` marque les champs à remplir, parcourus avec Tab. */
const SECTIONS: { title: string; hint: string; body: string[] }[] = [
  { title: 'Quand l’utiliser', hint: 'les cas où le skill s’applique', body: ['- ${1:situation qui déclenche ce skill}'] },
  { title: 'Étapes', hint: 'la marche à suivre, numérotée', body: ['1. ${1:première action}', '2. ${2:action suivante}'] },
  { title: 'Contraintes', hint: 'ce que l’agent ne doit pas faire', body: ['- ${1:limite à respecter}'] },
  { title: 'Format de la réponse', hint: 'la forme attendue du résultat', body: ['${1:structure exacte de la réponse}'] },
  { title: 'Exemple', hint: 'une demande et la réponse attendue', body: ['**Demande :** ${1:demande type}', '', '**Réponse attendue :** ${2:réponse modèle}'] },
  { title: 'Critères de fin', hint: 'comment savoir que le travail est terminé', body: ['- ${1:condition vérifiable}'] },
  { title: 'Erreurs fréquentes', hint: 'les pièges connus et leur parade', body: ['- ${1:piège} : ${2:comment l’éviter}'] },
]

/** Modèles insérés en tapant « / » en début de ligne. */
const SNIPPETS: { label: string; detail: string; text: string }[] = [
  ...SECTIONS.map((s) => ({ label: `/${s.title.toLowerCase().replace(/[’ ]+/g, '-')}`, detail: `section — ${s.hint}`, text: [`# ${s.title}`, ...s.body, ''].join(NL) })),
  { label: '/si-alors', detail: 'règle conditionnelle', text: '- Si ${1:condition}, alors ${2:action}. Sinon, ${3:autre action}.' },
  { label: '/code', detail: 'bloc de code', text: ['```${1:text}', '${2:contenu}', '```', ''].join(NL) },
  { label: '/tableau', detail: 'tableau à deux colonnes', text: ['| ${1:Colonne} | ${2:Colonne} |', '| --- | --- |', '| ${3:valeur} | ${4:valeur} |', ''].join(NL) },
  { label: '/bon-mauvais', detail: 'exemple à suivre et contre-exemple', text: ['**À faire :** ${1:bon exemple}', '', '**À éviter :** ${2:contre-exemple}', ''].join(NL) },
]

const FRONTMATTER_KEYS: { key: string; detail: string; text: string }[] = [
  { key: 'name', detail: 'identifiant : minuscules, chiffres et tirets', text: 'name: ${1:mon-skill}' },
  { key: 'description', detail: 'ce que fait le skill et quand l’utiliser', text: 'description: "${1:Ce que fait le skill. À utiliser pour…}"' },
  { key: 'allowed-tools', detail: 'limite l’agent à ces outils', text: ['allowed-tools:', '  - ${1:fs_read}'].join(NL) },
]

/** Clé du frontmatter à laquelle appartient la ligne `n`, ou `null` hors frontmatter. `inside` : la ligne est dans le bloc. */
function frontmatterAt(doc: Text, n: number): { inside: boolean; key: string | null; keys: string[] } {
  let open = 0
  for (let i = 1; i <= doc.lines && !open; i++) {
    const t = doc.line(i).text.trim()
    if (t === '---') open = i
    else if (t) break
  }
  if (!open || n <= open) return { inside: false, key: null, keys: [] }
  let key: string | null = null
  const keys: string[] = []
  let inside = true
  for (let i = open + 1; i <= doc.lines; i++) {
    const text = doc.line(i).text
    if (text.trim() === '---') {
      if (i <= n) inside = false
      break
    }
    const m = /^([A-Za-z_][\w-]*)\s*:/.exec(text)
    if (m) {
      keys.push(m[1])
      if (i <= n) key = m[1]
    }
  }
  return { inside, key, keys }
}

function completions(get: () => AssistSource) {
  return (ctx: CompletionContext): CompletionResult | null => {
    const { tools, offset } = get()
    const line = ctx.state.doc.lineAt(ctx.pos)
    const before = line.text.slice(0, ctx.pos - line.from)
    const toolOptions = (apply?: (name: string) => string): Completion[] => tools.map((t) => ({ label: t.name, type: 'function', info: t.description, apply: apply?.(t.name) }))

    // L'éditeur de la source montre le frontmatter ; celui du formulaire ne montre que les instructions.
    const fm = offset === 0 ? frontmatterAt(ctx.state.doc, line.number) : { inside: false, key: null, keys: [] }
    if (fm.inside) {
      const item = /^\s+-\s+([\w-]*)$/.exec(before)
      if (item && fm.key === 'allowed-tools') return { from: ctx.pos - item[1].length, options: toolOptions(), validFor: /^[\w-]*$/ }
      const inline = /^allowed-tools:\s.*?([\w-]*)$/.exec(before)
      if (inline) return { from: ctx.pos - inline[1].length, options: toolOptions(), validFor: /^[\w-]*$/ }
      const key = /^([A-Za-z-]*)$/.exec(before)
      if (key && (key[1] || ctx.explicit)) {
        const options = FRONTMATTER_KEYS.filter((k) => !fm.keys.includes(k.key) || line.text.startsWith(k.key)).map((k) => snippetCompletion(k.text, { label: k.key, type: 'property', detail: k.detail }))
        return options.length ? { from: line.from, options, validFor: /^[A-Za-z-]*$/ } : null
      }
      return null
    }

    const heading = /^(#{1,3})\s?[^#]*$/.exec(before)
    if (heading) {
      const options = SECTIONS.map((s, i) => snippetCompletion([`${heading[1]} ${s.title}`, ...s.body, ''].join(NL), { label: `${heading[1]} ${s.title}`, type: 'keyword', detail: s.hint, boost: -i }))
      return { from: line.from, options, validFor: /^#{1,3}\s?[^#]*$/ }
    }
    if (/^\/[\p{L}-]*$/u.test(before)) {
      const options = SNIPPETS.map((s, i) => snippetCompletion(s.text, { label: s.label, type: 'text', detail: s.detail, boost: -i }))
      return { from: line.from, options, validFor: /^\/[\p{L}-]*$/u }
    }
    const tick = /`([a-z0-9_]*)$/.exec(before)
    if (tick && tools.length > 0 && (before.match(/`/g)?.length ?? 0) % 2 === 1) {
      const closed = ctx.state.sliceDoc(ctx.pos, ctx.pos + 1) === '`'
      return { from: ctx.pos - tick[1].length, options: toolOptions((name) => (closed ? name : `${name}\``)), validFor: /^[a-z0-9_]*$/ }
    }
    if (ctx.explicit && !before.trim()) {
      return { from: line.from, options: SNIPPETS.map((s, i) => snippetCompletion(s.text, { label: s.label, type: 'text', detail: s.detail, boost: -i })) }
    }
    return null
  }
}

function diagnostics(get: () => AssistSource) {
  return (view: EditorView): Diagnostic[] => {
    const { problems, offset, fix } = get()
    const max = view.state.doc.length
    return problems
      .filter((p) => p.from >= offset)
      .map((p) => {
        const from = Math.min(p.from - offset, max)
        return {
          from,
          to: Math.max(from, Math.min(p.to - offset, max)),
          severity: p.severity,
          message: p.message,
          source: 'skill',
          actions: p.fix ? [{ name: p.fix.label, apply: () => fix(p) }] : undefined,
        }
      })
  }
}

/** Extensions d'assistance ; `get` est relu à chaque passe, pour suivre l'état courant de l'éditeur de skill. */
export function skillAssist(get: () => AssistSource): Extension[] {
  return [lintGutter(), linter(diagnostics(get), { delay: 250 }), autocompletion({ override: [completions(get)], activateOnTyping: true })]
}
