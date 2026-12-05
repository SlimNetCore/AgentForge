import { useState } from 'react'

import type { Agent } from '@/lib/types'
import { cn } from '@/lib/utils'

import type { Turn } from './TaskDetail'

const fmtDuration = (ms: number) => (ms < 1000 ? `${Math.round(ms)} ms` : ms < 60_000 ? `${(ms / 1000).toFixed(1)} s` : `${Math.floor(ms / 60_000)} min ${Math.round((ms % 60_000) / 1000)} s`)
const fmtTokens = (n: number) => (n >= 1000 ? `${(n / 1000).toFixed(1)} k` : `${n}`)

/** Couleur d'un agent : fixée par sa place dans la liste des agents, donc stable d'une exécution à l'autre. */
export const agentVizColor = (agents: Agent[], id: string) => `var(--viz-${(Math.max(0, agents.findIndex((a) => a.id === id)) % 8) + 1})`

interface Props {
  turns: Turn[]
  agents: Agent[]
  selected?: string
  onSelect: (key: string) => void
}

/**
 * Frise de l'exécution : une ligne par agent, une barre par passage, positionnée dans le temps.
 * Les passages simultanés (agents en parallèle, éléments traités à plusieurs) se lisent d'un coup d'œil.
 */
export function RunTimeline({ turns, agents, selected, onSelect }: Props) {
  const [hover, setHover] = useState<string | null>(null)
  if (turns.length === 0) return <p className="p-2 text-sm text-muted-foreground">Aucune étape enregistrée pour cette exécution.</p>

  const start = Math.min(...turns.map((t) => t.start))
  const end = Math.max(...turns.map((t) => t.end))
  const span = Math.max(1, end - start)
  const rows = [...new Set(turns.map((t) => t.agentId))]
  const name = (id: string) => agents.find((a) => a.id === id)?.name ?? (id === 'platform-orchestrator' ? 'Orchestrateur AgentForge' : 'Agent')
  const totalIn = turns.reduce((s, t) => s + t.usage.tokensIn, 0)
  const totalOut = turns.reduce((s, t) => s + t.usage.tokensOut, 0)
  const priced = turns.some((t) => t.usage.cost !== null)
  const totalCost = turns.reduce((s, t) => s + (t.usage.cost ?? 0), 0)

  return (
    <div className="grid gap-3">
      <div className="text-xs text-muted-foreground">
        Durée totale {fmtDuration(span)} · {turns.length} passage(s) · {fmtTokens(totalIn)} jetons en entrée, {fmtTokens(totalOut)} en sortie{priced && ` · ${totalCost.toFixed(totalCost < 1 ? 3 : 2)} $`}
      </div>
      <div className="grid grid-cols-[9rem_1fr] gap-x-3 gap-y-2">
        <span />
        <div className="relative h-4 text-[10px] text-muted-foreground tabular-nums">
          {[0, 0.25, 0.5, 0.75, 1].map((f) => (
            <span key={f} className={cn('absolute', f === 0 ? '' : f === 1 ? '-translate-x-full' : '-translate-x-1/2')} style={{ left: `${f * 100}%` }}>
              {fmtDuration(span * f)}
            </span>
          ))}
        </div>

        {rows.map((agentId) => {
          const mine = turns.filter((t) => t.agentId === agentId)
          const color = agentVizColor(agents, agentId)
          return (
            <div key={agentId} className="contents">
              <span className="flex items-center justify-end gap-1.5 truncate text-right text-xs" title={name(agentId)}>
                <span className="truncate">{name(agentId)}</span>
                <span className="size-2.5 shrink-0 rounded-sm" style={{ background: color }} />
              </span>
              <div className="relative h-6">
                {[0, 0.25, 0.5, 0.75, 1].map((f) => (
                  <div key={f} className="absolute inset-y-0 border-l" style={{ left: `${f * 100}%`, borderColor: 'var(--viz-grid)' }} />
                ))}
                {mine.map((t) => {
                  const left = ((t.start - start) / span) * 100
                  const width = Math.max(0.6, ((t.end - t.start) / span) * 100)
                  return (
                    <button
                      key={t.key}
                      type="button"
                      onClick={() => onSelect(t.key)}
                      onMouseEnter={() => setHover(t.key)}
                      onMouseLeave={() => setHover(null)}
                      aria-label={`${name(agentId)}, passage ${t.n}, ${fmtDuration(t.end - t.start)}`}
                      className={cn(
                        'absolute top-1 h-4 min-w-1.5 rounded-[4px] ring-offset-background transition-opacity',
                        t.status === 'running' && 'animate-pulse',
                        selected === t.key && 'ring-2 ring-foreground ring-offset-1',
                        hover !== null && hover !== t.key && 'opacity-60',
                      )}
                      style={{ left: `${left}%`, width: `${width}%`, background: color }}
                    >
                      {t.status === 'error' && <span className="absolute -top-1 -right-1 flex size-3 items-center justify-center rounded-full bg-background text-[9px] leading-none font-bold" style={{ color: 'var(--viz-critical)' }}>!</span>}
                      {hover === t.key && (
                        <span className={cn('pointer-events-none absolute bottom-full z-20 mb-2 w-max max-w-64 rounded-md border bg-popover px-2 py-1.5 text-left text-xs font-normal text-popover-foreground shadow-lg', left > 60 ? 'right-0' : 'left-0')}>
                          <span className="block font-medium">
                            {name(agentId)} · passage {t.n}
                          </span>
                          <span className="block text-muted-foreground">
                            Début à {fmtDuration(t.start - start)} · durée {fmtDuration(t.end - t.start)}
                          </span>
                          <span className="block text-muted-foreground">
                            {t.toolCalls} outil(s) · {t.decisions} décision(s)
                            {t.errors > 0 && ` · ${t.errors} erreur(s)`}
                          </span>
                          {(t.usage.tokensIn > 0 || t.usage.tokensOut > 0) && (
                            <span className="block text-muted-foreground">
                              {fmtTokens(t.usage.tokensIn)} jetons en entrée · {fmtTokens(t.usage.tokensOut)} en sortie
                              {t.usage.cost !== null && ` · ${t.usage.cost.toFixed(3)} $`}
                            </span>
                          )}
                          <span className="block text-muted-foreground">{t.status === 'running' ? 'En cours' : t.status === 'error' ? 'Sans réponse finale (échec ou interruption)' : 'Terminé'}</span>
                        </span>
                      )}
                    </button>
                  )
                })}
              </div>
            </div>
          )
        })}
      </div>
      <p className="text-xs text-muted-foreground">Cliquez une barre pour ouvrir le détail du passage. Les barres superposées dans le temps ont tourné en parallèle.</p>
    </div>
  )
}
