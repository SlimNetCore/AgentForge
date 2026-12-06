import { ChevronDown, ChevronRight, Wrench } from 'lucide-react'
import { useState } from 'react'

import type { AgentStep } from '@/lib/types'

/** Libellé des outils de construction de l'Assistant. */
export const BUILD_TOOLS: Record<string, string> = {
  create_agent: 'Création d’un agent',
  create_skill: 'Création d’un skill',
  create_pipeline: 'Création du pipeline',
  add_agent_to_pipeline: 'Ajout d’un agent au pipeline',
  link_agents: 'Liaison des agents',
  set_pipeline_mode: 'Réglage du mode',
  describe_pipeline: 'Vérification du pipeline',
  open_in_studio: 'Mise en page dans le Studio',
  platform_overview: 'Lecture de l’existant',
}

/** Outils qui ne modifient rien : ils ne justifient pas de relire agents et pipelines. */
export const READ_ONLY_TOOLS = new Set(['platform_overview', 'describe_pipeline'])

/** Phrase lisible pour une action de construction, d'après ses arguments. */
export function describeAction(name: string, content: string): string | null {
  let a: Record<string, unknown> = {}
  try {
    a = JSON.parse(content) as Record<string, unknown>
  } catch {
    /* arguments illisibles : on garde le libellé générique */
  }
  const s = (k: string) => (typeof a[k] === 'string' ? (a[k] as string) : '')
  switch (name) {
    case 'create_pipeline':
      return `Pipeline « ${s('name')} » créé`
    case 'create_agent':
      return `Agent « ${s('name')} »${s('role') ? ` (${s('role')})` : ''} créé`
    case 'create_skill':
      return `Skill « ${s('name')} » créé`
    case 'add_agent_to_pipeline':
      return `« ${s('agent')} » ajouté à « ${s('pipeline')} »`
    case 'link_agents':
      return `Lien ${s('kind') || 'delegation'} : ${s('from')} → ${s('to')}`
    case 'set_pipeline_mode':
      return `Mode ${s('mode') === 'harness' ? 'harnais' : 'graphe'} réglé`
    default:
      return null
  }
}

export interface Card {
  id: string
  name: string
  label: string
  args: string
  result: string | null
  isError: boolean
}

/** Une carte par appel d'outil, avec le résultat de l'étape « observation » qui le suit. */
export function cardsFromSteps(steps: AgentStep[]): Card[] {
  const sorted = [...steps].sort((a, b) => a.seq - b.seq)
  const cards: Card[] = []
  for (const [i, s] of sorted.entries()) {
    if (s.kind !== 'tool_call' || !s.name) continue
    const next = sorted.slice(i + 1).find((x) => x.kind === 'observation' || x.kind === 'tool_call')
    const observed = next?.kind === 'observation' && next.name === s.name ? next : null
    cards.push({ id: s.id, name: s.name, label: describeAction(s.name, s.content) ?? BUILD_TOOLS[s.name] ?? s.name, args: s.content, result: observed?.content ?? null, isError: observed?.is_error ?? false })
  }
  return cards
}

function pretty(text: string): string {
  try {
    return JSON.stringify(JSON.parse(text), null, 2)
  } catch {
    return text
  }
}

/** Une action de l'Assistant : une ligne, qui se déplie sur ses arguments et son résultat. */
export function ActionCard({ card }: { card: Card }) {
  const [open, setOpen] = useState(false)
  return (
    <div className="rounded-md border bg-card/50 text-xs" data-testid="action-card">
      <button type="button" className="flex w-full items-center gap-1.5 px-2 py-1 text-left hover:bg-accent/40" onClick={() => setOpen((o) => !o)}>
        {open ? <ChevronDown className="size-3 shrink-0" /> : <ChevronRight className="size-3 shrink-0" />}
        <Wrench className="size-3 shrink-0 text-muted-foreground" />
        <span className="truncate">{card.label}</span>
        {BUILD_TOOLS[card.name] ? null : <span className="text-muted-foreground">(outil {card.name})</span>}
        {card.result === null ? <span className="ml-auto animate-pulse text-state-waiting">…</span> : card.isError ? <span className="ml-auto text-state-error">échec</span> : <span className="ml-auto text-state-success">✓</span>}
      </button>
      {open && (
        <div className="grid gap-1.5 border-t px-2 py-1.5">
          <div>
            <div className="text-[10px] uppercase text-muted-foreground">Arguments</div>
            <pre className="max-h-40 overflow-auto whitespace-pre-wrap break-words">{pretty(card.args)}</pre>
          </div>
          {card.result !== null && (
            <div>
              <div className="text-[10px] uppercase text-muted-foreground">Résultat</div>
              <pre className={`max-h-40 overflow-auto whitespace-pre-wrap break-words ${card.isError ? 'text-state-error' : ''}`}>{pretty(card.result)}</pre>
            </div>
          )}
        </div>
      )}
    </div>
  )
}
