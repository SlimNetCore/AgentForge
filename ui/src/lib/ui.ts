import type { EdgeKind, MessageKind, TaskStatus } from './types'

export const EDGE_KINDS: { value: EdgeKind; label: string; hint: string; color: string }[] = [
  { value: 'delegation', label: 'Délégation', hint: 'B reçoit la sortie de A (séquentiel)', color: '#60a5fa' },
  { value: 'parallel', label: 'Parallèle', hint: 'Fan-out : exécuté en même temps que ses frères', color: '#a78bfa' },
  { value: 'approval', label: 'Validation', hint: 'Pause : un humain valide (ou corrige) la sortie de A avant B', color: '#f472b6' },
  { value: 'map', label: 'Pour chaque élément', hint: 'B est exécuté une fois par élément de la liste produite par A, puis les résultats sont assemblés', color: '#34d399' },
  { value: 'review', label: 'Revue', hint: 'B relit A en boucle jusqu’à approbation', color: '#fbbf24' },
  { value: 'loop', label: 'Boucle jusqu’à condition', hint: 'B traite la production de A ; A la reprend avec le retour de B, jusqu’à ce que B réponde avec le mot-clé d’arrêt (ou au nombre de tours max.)', color: '#fb923c' },
  { value: 'dialogue', label: 'Dialogue (deux sens)', hint: 'A et B s’écrivent à tour de rôle, jusqu’au mot-clé d’arrêt ou au nombre de tours max. ; le résultat est toute la conversation', color: '#2dd4bf' },
]

export const edgeColor = (k: EdgeKind) => EDGE_KINDS.find((e) => e.value === k)?.color ?? '#94a3b8'
export const edgeLabel = (k: EdgeKind) => EDGE_KINDS.find((e) => e.value === k)?.label ?? k

export const MESSAGE_LABELS: Record<MessageKind, string> = {
  spec: 'Spécification',
  request: 'Demande',
  response: 'Réponse',
  approval: 'Approbation',
  rejection: 'Rejet',
  system: 'Système',
}

export const MESSAGE_COLORS: Record<MessageKind, string> = {
  spec: 'bg-blue-500/15 text-blue-300',
  request: 'bg-state-waiting/15 text-state-waiting',
  response: 'bg-slate-500/15 text-slate-300',
  approval: 'bg-state-success/15 text-state-success',
  rejection: 'bg-state-error/15 text-state-error',
  system: 'bg-slate-500/15 text-slate-300',
}

export const TASK_LABELS: Record<TaskStatus, string> = {
  pending: 'En attente',
  running: 'En cours',
  succeeded: 'Réussie',
  failed: 'Échec',
  cancelled: 'Annulée',
}

export const TASK_COLORS: Record<TaskStatus, string> = {
  pending: 'bg-state-idle/15 text-state-idle',
  running: 'bg-state-running/15 text-state-running',
  succeeded: 'bg-state-success/15 text-state-success',
  failed: 'bg-state-error/15 text-state-error',
  cancelled: 'bg-state-idle/15 text-state-idle',
}

export function timeAgo(iso: string | null | undefined): string {
  if (!iso) return '—'
  const s = Math.max(0, Math.round((Date.now() - new Date(iso).getTime()) / 1000))
  if (s < 60) return `il y a ${s} s`
  if (s < 3600) return `il y a ${Math.floor(s / 60)} min`
  if (s < 86400) return `il y a ${Math.floor(s / 3600)} h`
  return new Date(iso).toLocaleDateString('fr-FR')
}

export const SKILL_TEMPLATE = `---
name: mon_skill
description: Ce que fait cette compétence
allowed-tools:
  - fs_read
---

# Instructions
1. Étape 1
2. Étape 2

# Contraintes
- …
`
