/** Logique pure de la zone de saisie : mentions `@`, commandes `/`. */

export interface Trigger {
  kind: '@' | '/'
  query: string
  start: number
}

/** Élément joint au message. */
export interface Mention {
  kind: 'agent' | 'pipeline' | 'kb'
  id: string
  label: string
}

/** Le mot sous le curseur est-il une mention (`@` après un espace ou en début) ou une commande (`/` tout au début) ? */
export function detectTrigger(text: string, caret: number): Trigger | null {
  let start = caret
  while (start > 0 && !/\s/.test(text[start - 1])) start--
  const token = text.slice(start, caret)
  if (token.startsWith('@')) return { kind: '@', query: token.slice(1), start }
  if (token.startsWith('/') && start === 0) return { kind: '/', query: token.slice(1), start }
  return null
}

const plain = (s: string) => s.normalize('NFD').replace(/[̀-ͯ]/g, '').toLowerCase()

/** Éléments dont le nom contient la recherche (accents et casse ignorés), ceux qui commencent par elle d'abord, 8 au plus. */
export function filterMentionItems<T extends { label: string }>(query: string, items: T[]): T[] {
  const q = plain(query.trim())
  const hits = items.filter((i) => plain(i.label).includes(q))
  const starts = hits.filter((i) => plain(i.label).startsWith(q))
  return [...starts, ...hits.filter((i) => !starts.includes(i))].slice(0, 8)
}

/** Remplace le mot déclencheur par la mention choisie ; renvoie le texte et la nouvelle position du curseur. */
export function insertMention(text: string, trigger: Trigger, caret: number, label: string): { text: string; caret: number } {
  const inserted = `@${label} `
  return { text: `${text.slice(0, trigger.start)}${inserted}${text.slice(caret)}`, caret: trigger.start + inserted.length }
}

export interface Command {
  name: string
  hint: string
  /** Élément à joindre pour que la commande ait un sens. */
  needs: 'pipeline-or-agent' | 'text' | null
}

export const COMMANDS: Command[] = [
  { name: 'nouveau', hint: 'Créer un pipeline : /nouveau suivi du but', needs: 'text' },
  { name: 'expliquer', hint: 'Expliquer un pipeline ou un agent (à joindre avec @)', needs: 'pipeline-or-agent' },
  { name: 'optimiser', hint: 'Proposer des améliorations pour un pipeline (à joindre avec @)', needs: 'pipeline-or-agent' },
  { name: 'auditer', hint: 'Auditer le coût et la robustesse (un pipeline joint, ou tous)', needs: null },
]

export type CommandResult = { ok: true; text: string } | { ok: false; help: string }

/** Message envoyé pour une commande, ou l'aide si ce qu'elle exige manque. */
export function commandMessage(cmd: Command, mentions: Mention[], arg: string): CommandResult {
  const target = mentions.find((m) => m.kind === 'pipeline' || m.kind === 'agent')
  switch (cmd.name) {
    case 'nouveau':
      return arg.trim() ? { ok: true, text: `Crée un pipeline pour : ${arg.trim()}` } : { ok: false, help: 'Écrivez le but après la commande, par exemple « /nouveau trier mes e-mails ».' }
    case 'expliquer':
      return target
        ? { ok: true, text: `Explique en termes simples comment fonctionne « ${target.label} » : le rôle de chaque agent, l'enchaînement, et ses points faibles.` }
        : { ok: false, help: 'Joignez un pipeline ou un agent avec @ avant de lancer /expliquer.' }
    case 'optimiser':
      return target
        ? { ok: true, text: `Analyse « ${target.label} » et propose des améliorations concrètes (qualité, vitesse, coût). N'applique rien avant mon accord.` }
        : { ok: false, help: 'Joignez un pipeline avec @ avant de lancer /optimiser.' }
    default:
      return { ok: true, text: `Audite ${target ? `« ${target.label} »` : 'tous mes pipelines'} : modèles choisis, limites d'itérations, boucles sans condition d'arrêt, outils trop larges. Donne les risques de coût et de robustesse, classés.` }
  }
}

/** `/nom reste` : la commande connue qu'il désigne, sinon `null` (un chemin comme `/etc/hosts` reste un message ordinaire). */
export function parseCommand(message: string): { command: Command; arg: string } | null {
  const m = /^\/(\S+)\s*([\s\S]*)$/.exec(message.trim())
  const command = m ? COMMANDS.find((c) => c.name === m[1]) : undefined
  return m && command ? { command, arg: m[2] } : null
}
