import { FileCog, GitBranch, Globe, Hourglass, SquareTerminal, Workflow, type LucideIcon } from 'lucide-react'

import type { NodeConfig } from '@/lib/types'

export type NodeKind = NodeConfig['kind']

/** Marqueurs rendus par un nœud « condition » : à poser comme condition des liens sortants. */
export const TRUE_MARK = '[[VRAI]]'
export const FALSE_MARK = '[[FAUX]]'

/** Les nœuds non-IA : exécutés sans modèle, de façon déterministe. */
export const NODE_KINDS: Record<NodeKind, { label: string; icon: LucideIcon; hint: string; initial: NodeConfig }> = {
  condition: {
    label: 'Condition',
    icon: GitBranch,
    hint: 'Teste la donnée reçue et oriente la suite : les liens sortants s’activent sur [[VRAI]] ou [[FAUX]].',
    initial: { kind: 'condition', rule: 'contains:APPROVED' },
  },
  transform: {
    label: 'Transformation',
    icon: FileCog,
    hint: 'Compose un texte à partir d’un gabarit : extrait des champs, reformate, assemble.',
    initial: { kind: 'transform', template: '{{sortie}}' },
  },
  http: {
    label: 'Requête HTTP',
    icon: Globe,
    hint: 'Appelle une API ou un webhook ; la sortie est le corps de la réponse.',
    initial: { kind: 'http', method: 'POST', url: 'https://', headers: '', body: '{{sortie}}' },
  },
  script: {
    label: 'Script',
    icon: SquareTerminal,
    hint: 'Lance une commande ; la donnée reçue arrive sur son entrée standard, la sortie est ce qu’elle écrit.',
    initial: { kind: 'script', command: '' },
  },
  wait: {
    label: 'Attente',
    icon: Hourglass,
    hint: 'Attend, puis transmet la donnée reçue telle quelle.',
    initial: { kind: 'wait', seconds: 30 },
  },
  pipeline: {
    label: 'Sous-pipeline',
    icon: Workflow,
    hint: 'Lance un autre pipeline comme une seule étape ; la sortie du nœud est son résultat.',
    initial: { kind: 'pipeline', pipeline_id: '', input: '' },
  },
}

export const nodeMeta = (kind: string | null | undefined) => (kind && kind in NODE_KINDS ? NODE_KINDS[kind as NodeKind] : undefined)
