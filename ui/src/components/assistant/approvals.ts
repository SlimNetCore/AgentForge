import type { HumanRequest } from '@/lib/types'

export type AssistantMode = 'ask' | 'auto' | 'plan'

export const MODES: { value: AssistantMode; label: string; hint: string }[] = [
  { value: 'ask', label: 'Demander', hint: 'L’Assistant demande votre accord avant chaque modification (création, changement de lien…).' },
  { value: 'auto', label: 'Accepter les modifications', hint: 'L’Assistant agit seul ; vous pouvez annuler un tour ensuite.' },
  { value: 'plan', label: 'Plan seulement', hint: 'L’Assistant lit et propose, il ne modifie rien.' },
]

/** Demandes d'accord du tour en cours (les questions des agents ne sont pas concernées). */
export function approvalsFor(pending: HumanRequest[], taskId: string | null): HumanRequest[] {
  if (!taskId) return []
  return pending.filter((r) => r.task_id === taskId && r.kind === 'confirmation')
}

/** Réponse envoyée au serveur : « approve » ou « deny: raison ». */
export function answerFor(approved: boolean, reason: string): string {
  const why = reason.trim()
  return approved ? 'approve' : why ? `deny: ${why}` : 'deny'
}

/** Résumé en une phrase d'un retour en arrière. */
export function undoSummary(report: { undone: string[]; skipped: string[] }): string {
  const n = report.undone.length
  const s = report.skipped.length
  const done = n === 0 ? 'Rien n’a été annulé' : n === 1 ? '1 changement annulé' : `${n} changements annulés`
  if (s === 0) return `${done}.`
  return `${done} ; ${s === 1 ? '1 élément laissé' : `${s} éléments laissés`} car modifié${s > 1 ? 's' : ''} depuis par quelqu’un d’autre.`
}
