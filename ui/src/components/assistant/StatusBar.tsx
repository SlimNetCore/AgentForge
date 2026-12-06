import type { SessionUsage } from '@/lib/api'

import { MODES, type AssistantMode } from './approvals'

const fmt = (n: number) => n.toLocaleString('fr-FR')

/** Barre d'état : modèle, mode, jetons, coût, remplissage du contexte (orange dès 70 %). */
export function StatusBar({ model, mode, usage }: { model: string; mode: AssistantMode | null; usage: SessionUsage | null }) {
  const pct = usage && usage.context_limit > 0 ? Math.min(100, Math.round((usage.context_tokens / usage.context_limit) * 100)) : 0
  const modeLabel = MODES.find((m) => m.value === mode)?.label
  return (
    <div className="flex flex-wrap items-center gap-x-4 gap-y-1 border-t px-3 py-1 text-[11px] text-muted-foreground" data-testid="status-bar">
      <span title="Modèle de la conversation">{model || 'aucun modèle'}</span>
      {modeLabel && <span title="Mode de permission">{modeLabel}</span>}
      {usage && (
        <>
          <span title="Jetons envoyés et reçus par cette conversation">{fmt(usage.input_tokens + usage.output_tokens)} jetons</span>
          <span title="Coût d'après les tarifs réglés dans les paramètres">{usage.cost_usd === null ? 'coût —' : `${usage.cost_usd.toFixed(usage.cost_usd < 1 ? 4 : 2)} $`}</span>
          <span className="flex items-center gap-1.5" title={`Contexte : environ ${fmt(usage.context_tokens)} jetons sur ${fmt(usage.context_limit)}. Quand il se remplit, les anciens messages sont résumés.`}>
            contexte
            <span className="h-1.5 w-24 overflow-hidden rounded bg-muted">
              <span className={`block h-full ${pct >= 70 ? 'bg-state-waiting' : 'bg-primary'}`} style={{ width: `${pct}%` }} />
            </span>
            {pct} %
          </span>
        </>
      )}
    </div>
  )
}
