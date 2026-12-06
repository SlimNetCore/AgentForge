import { Check, Plus, Search, X } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'

import { ConfirmDelete } from '@/components/ConfirmDelete'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { api, errorMessage } from '@/lib/api'
import type { Skill } from '@/lib/types'
import { cn } from '@/lib/utils'
import { useAppStore } from '@/stores/app'
import { useLiveStore } from '@/stores/live'

import { SkillEditor } from './SkillEditor'

type Filter = 'all' | 'static' | 'learned'
const FILTERS: { value: Filter; label: string }[] = [
  { value: 'all', label: 'Tous' },
  { value: 'static', label: 'Écrits' },
  { value: 'learned', label: 'Appris' },
]

/** Bibliothèque de skills : liste avec recherche à gauche, éditeur à droite. */
export function SkillsPanel() {
  const agents = useAppStore((s) => s.agents)
  const finished = useLiveStore((s) => s.finishedCount)
  const [skills, setSkills] = useState<Skill[]>([])
  const [selected, setSelected] = useState<string | 'new' | null>(null)
  const [query, setQuery] = useState('')
  const [filter, setFilter] = useState<Filter>('all')
  const [error, setError] = useState<string | null>(null)
  // Sélection multiple pour supprimer plusieurs skills d'un coup.
  const [checked, setChecked] = useState<Set<string>>(new Set())
  const toggleChecked = (id: string) =>
    setChecked((prev) => {
      const next = new Set(prev)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })

  const reload = useCallback(async () => setSkills(await api.skillList()), [])
  useEffect(() => {
    void reload().catch((e) => setError(errorMessage(e)))
  }, [reload, finished])

  const guard = (p: Promise<unknown>) => {
    setError(null)
    p.then(reload).catch((e) => setError(errorMessage(e)))
  }

  const pending = skills.filter((s) => s.status === 'pending')
  const q = query.trim().toLowerCase()
  const visible = skills.filter(
    (s) => s.status !== 'pending' && (filter === 'all' || s.origin === filter) && (!q || s.name.toLowerCase().includes(q) || s.description.toLowerCase().includes(q) || s.content.toLowerCase().includes(q)),
  )
  const current = skills.find((s) => s.id === selected) ?? null
  const ownerName = (id: string | null) => agents.find((a) => a.id === id)?.name

  return (
    <div className="grid h-full min-h-0 grid-cols-[300px_1fr]">
      <div className="flex min-h-0 flex-col border-r">
        <div className="grid gap-2 p-3">
          <div className="flex items-center justify-between">
            <span className="text-sm font-medium">Skills ({skills.length})</span>
            <Button size="sm" onClick={() => setSelected('new')}>
              <Plus className="size-3.5" /> Nouveau
            </Button>
          </div>
          <div className="relative">
            <Search className="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-muted-foreground" />
            <Input className="pl-7" value={query} placeholder="Rechercher…" onChange={(e) => setQuery(e.target.value)} />
          </div>
          <div className="flex overflow-hidden rounded-md border text-xs">
            {FILTERS.map((f) => (
              <button key={f.value} type="button" onClick={() => setFilter(f.value)} className={cn('flex-1 px-2 py-1', filter === f.value ? 'bg-accent font-medium' : 'text-muted-foreground hover:bg-accent/50')}>
                {f.label}
              </button>
            ))}
          </div>
        </div>
        <div className="flex-1 overflow-y-auto px-3 pb-3">
          {error && <p className="mb-2 text-xs text-destructive">{error}</p>}
          {pending.length > 0 && (
            <div className="mb-3 rounded-lg border border-state-waiting/40 bg-state-waiting/5 p-2">
              <div className="mb-1 flex items-center justify-between gap-2 text-xs font-medium text-state-waiting">
                <span>Appris par les agents, à valider ({pending.length})</span>
                <ConfirmDelete
                  title={`Supprimer les ${pending.length} skill(s) à valider ?`}
                  description="Tous les skills appris en attente de validation sont supprimés définitivement."
                  onConfirm={async () => {
                    for (const s of pending) await api.skillDelete(s.id)
                    if (selected && pending.some((s) => s.id === selected)) setSelected(null)
                    await reload()
                  }}
                  size="icon-xs"
                  triggerTitle="Tout supprimer"
                />
              </div>
              {pending.map((s) => (
                <div key={s.id} className="flex items-center justify-between gap-2 py-1 text-sm">
                  <button type="button" className="min-w-0 truncate text-left hover:underline" onClick={() => setSelected(s.id)}>
                    {s.name}
                  </button>
                  <span className="flex shrink-0 gap-1">
                    <Button size="icon-xs" variant="outline" title="Approuver" onClick={() => guard(api.skillSetStatus(s.id, 'approved'))}>
                      <Check />
                    </Button>
                    <Button size="icon-xs" variant="outline" title="Rejeter" onClick={() => guard(api.skillSetStatus(s.id, 'rejected'))}>
                      <X />
                    </Button>
                    <ConfirmDelete
                      title={`Supprimer « ${s.name} » ?`}
                      description="Ce skill appris est supprimé définitivement, et retiré des agents qui l’utilisent."
                      onConfirm={async () => {
                        await api.skillDelete(s.id)
                        if (selected === s.id) setSelected(null)
                        await reload()
                      }}
                      size="icon-xs"
                      triggerTitle="Supprimer ce skill"
                    />
                  </span>
                </div>
              ))}
            </div>
          )}
          {checked.size > 0 && (
            <div className="mb-2 flex items-center justify-between gap-2 rounded-md border bg-muted/40 px-2 py-1 text-xs">
              <span>{checked.size} sélectionné(s)</span>
              <span className="flex items-center gap-1">
                <button type="button" className="text-muted-foreground hover:underline" onClick={() => setChecked(new Set())}>
                  Annuler
                </button>
                <ConfirmDelete
                  title={`Supprimer ${checked.size} skill(s) ?`}
                  description="Ils sont retirés de tous les agents qui les utilisent. Cette action est définitive."
                  onConfirm={async () => {
                    for (const id of checked) await api.skillDelete(id)
                    if (selected && checked.has(selected)) setSelected(null)
                    setChecked(new Set())
                    await reload()
                  }}
                  size="icon-xs"
                  triggerTitle="Supprimer la sélection"
                />
              </span>
            </div>
          )}
          <ul className="flex flex-col gap-1.5">
            {visible.map((s) => (
              <li key={s.id} className="flex items-start gap-1.5">
                <input type="checkbox" className="mt-3" aria-label={`Sélectionner ${s.name}`} checked={checked.has(s.id)} onChange={() => toggleChecked(s.id)} />
                <button type="button" onClick={() => setSelected(s.id)} className={cn('min-w-0 flex-1 rounded-lg border p-2 text-left text-sm hover:bg-accent', selected === s.id && 'bg-accent ring-1 ring-primary/40')}>
                  <div className="flex items-center justify-between gap-2">
                    <span className="truncate font-medium">{s.name}</span>
                    <Badge variant="outline" className={cn(s.status === 'rejected' && 'text-state-error')}>
                      {s.status === 'rejected' ? 'rejeté' : s.origin === 'learned' ? 'appris' : 'écrit'}
                    </Badge>
                  </div>
                  <div className="line-clamp-2 text-xs text-muted-foreground">{s.description}</div>
                  {s.agent_id && <div className="mt-0.5 text-[11px] text-muted-foreground/80">Appris par {ownerName(s.agent_id) ?? 'un agent supprimé'}</div>}
                </button>
                {s.origin === 'learned' && (
                  <ConfirmDelete
                    title={`Supprimer « ${s.name} » ?`}
                    description="Ce skill appris est supprimé définitivement, et retiré des agents qui l’utilisent."
                    onConfirm={async () => {
                      await api.skillDelete(s.id)
                      if (selected === s.id) setSelected(null)
                      await reload()
                    }}
                    size="icon-xs"
                    triggerTitle="Supprimer ce skill appris"
                  />
                )}
              </li>
            ))}
            {visible.length === 0 && <li className="p-2 text-xs text-muted-foreground">{skills.length === 0 ? 'Aucun skill pour l’instant.' : 'Aucun skill ne correspond.'}</li>}
          </ul>
        </div>
      </div>

      <div className="min-h-0">
        {selected === null ? (
          <div className="flex h-full flex-col items-center justify-center gap-3 p-6 text-center">
            <p className="max-w-md text-sm text-muted-foreground">
              Un skill est une compétence réutilisable : des instructions que l’agent applique quand la situation s’y prête, avec éventuellement une liste d’outils autorisés. Sélectionnez-en un, ou créez-en un à partir d’un modèle.
            </p>
            <Button onClick={() => setSelected('new')}>
              <Plus className="size-4" /> Nouveau skill
            </Button>
          </div>
        ) : selected !== 'new' && !current ? null : (
          <SkillEditor
            key={selected === 'new' ? 'new' : `${selected}:${current?.content.length ?? 0}`}
            skill={selected === 'new' ? null : current}
            skills={skills}
            agents={agents}
            onSaved={(id) => {
              void reload().then(() => setSelected(id))
            }}
            onDeleted={() => {
              setSelected(null)
              void reload()
            }}
          />
        )}
      </div>
    </div>
  )
}
