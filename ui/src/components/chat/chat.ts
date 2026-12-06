// Fonctions pures du chat de connaissance (modifier, régénérer, noter, exporter, trier).
import type { Citation } from '../../lib/types.ts'

export interface ChatMsg {
  role: 'user' | 'assistant'
  content: string
  citations?: Citation[]
  /** Question réécrite en question autonome pour la recherche. */
  rewritten?: string
  error?: string
  /** Note donnée à une réponse. */
  feedback?: 'up' | 'down'
}

export interface Edit {
  msgs: ChatMsg[]
  question: string
}

/** Modifier le message `index` : on le retire avec tout ce qui suit et on rend sa question. `null` si ce n'est pas une question. */
export function truncateForEdit(msgs: ChatMsg[], index: number): Edit | null {
  const m = msgs[index]
  if (!m || m.role !== 'user') return null
  return { msgs: msgs.slice(0, index), question: m.content }
}

/** Régénérer : la dernière question, sa réponse retirée. `null` sans question suivie d'une réponse. */
export function regenerateSource(msgs: ChatMsg[]): Edit | null {
  const n = msgs.length
  if (n < 2 || msgs[n - 1].role !== 'assistant' || msgs[n - 2].role !== 'user') return null
  return { msgs: msgs.slice(0, n - 2), question: msgs[n - 2].content }
}

/** Note la réponse `index` ; la même note une seconde fois la retire. Ne modifie pas l'original. */
export function setFeedback(msgs: ChatMsg[], index: number, value: 'up' | 'down' | null): ChatMsg[] {
  if (msgs[index]?.role !== 'assistant') return msgs
  return msgs.map((m, i) => {
    if (i !== index) return m
    const { feedback: _old, ...rest } = m
    return value && m.feedback !== value ? { ...rest, feedback: value } : rest
  })
}

/** Conversation en Markdown : questions, réponses, sources (chemin et lignes, jamais d'extrait) et notes. */
export function toMarkdown(title: string, agentName: string, msgs: ChatMsg[]): string {
  const out = [`# ${title.trim() || 'Conversation'}`, '', `Agent : ${agentName}`]
  for (const m of msgs) {
    if (m.role === 'user') {
      out.push('', '**Question**', '', m.content)
      continue
    }
    out.push('', '**Réponse**' + (m.feedback === 'up' ? ' 👍' : m.feedback === 'down' ? ' 👎' : ''), '', m.content || (m.error ? `_Erreur : ${m.error}_` : ''))
    if (m.citations?.length) {
      out.push('', 'Sources :')
      for (const c of m.citations) out.push(`- [${c.index}] ${c.path} (lignes ${c.start_line}-${c.end_line})`)
    }
  }
  return out.join('\n') + '\n'
}

/** Les `max` conversations les plus récentes, la plus récente d'abord. */
export function keepRecent<T extends { updated: number }>(convs: T[], max: number): T[] {
  return [...convs].sort((a, b) => b.updated - a.updated).slice(0, max)
}
