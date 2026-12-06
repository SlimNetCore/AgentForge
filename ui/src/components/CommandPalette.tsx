import { Activity, BookOpen, Bot, Hammer, Inbox, LayoutDashboard, Moon, Rocket, Rows3, Search, Settings, Sun, Workflow } from 'lucide-react'
import { useEffect, useMemo, useRef, useState } from 'react'

import { cn } from '@/lib/utils'
import { useInbox } from '@/stores/inbox'
import { useOnboarding } from '@/stores/onboarding'
import { useAppStore, type View } from '@/stores/app'
import { usePrefs } from '@/stores/prefs'

interface Command {
  id: string
  group: string
  label: string
  hint?: string
  icon: typeof Search
  run: () => void
}

const VIEWS: { view: View; label: string; icon: typeof Search; key: string }[] = [
  { view: 'studio', label: 'Studio', icon: Workflow, key: '1' },
  { view: 'dashboard', label: 'Dashboard', icon: LayoutDashboard, key: '2' },
  { view: 'monitor', label: 'Suivi des agents', icon: Activity, key: '3' },
  { view: 'assistant', label: 'Assistant', icon: Hammer, key: '4' },
  { view: 'knowledge', label: 'Connaissance & Chat', icon: BookOpen, key: '5' },
  { view: 'settings', label: 'Connecteurs & Paramètres', icon: Settings, key: '6' },
]

const fold = (s: string) => s.normalize('NFD').replace(new RegExp('[\\u0300-\\u036f]', 'g'), '').toLowerCase()

/**
 * Palette de commandes (Ctrl+K) : aller à une vue, ouvrir un pipeline ou un agent, changer l'affichage.
 * Raccourcis globaux : Ctrl+1 à Ctrl+5 pour les vues.
 */
export function CommandPalette() {
  const { agents, pipelines, setView, setPipelineId, focusAgent } = useAppStore()
  const { theme, density, setTheme, setDensity } = usePrefs()
  const [open, setOpen] = useState(false)
  const [query, setQuery] = useState('')
  const [index, setIndex] = useState(0)
  const input = useRef<HTMLInputElement>(null)
  const list = useRef<HTMLUListElement>(null)

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const mod = e.ctrlKey || e.metaKey
      if (mod && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        setOpen((o) => !o)
      } else if (mod && !e.shiftKey && !e.altKey && e.key >= '1' && e.key <= '6') {
        e.preventDefault()
        setView(VIEWS[Number(e.key) - 1].view)
      } else if (e.key === 'Escape') {
        setOpen(false)
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [setView])

  useEffect(() => {
    if (open) {
      setQuery('')
      setIndex(0)
      // Le champ n'existe qu'après le rendu de la fenêtre.
      window.setTimeout(() => input.current?.focus(), 0)
    }
  }, [open])

  const commands = useMemo<Command[]>(
    () => [
      ...VIEWS.map((v) => ({ id: `view:${v.view}`, group: 'Aller à', label: v.label, hint: `Ctrl+${v.key}`, icon: v.icon, run: () => setView(v.view) })),
      ...pipelines.map((p) => ({
        id: `pipeline:${p.id}`,
        group: 'Pipelines',
        label: p.name,
        hint: p.enabled ? undefined : 'inactif',
        icon: Workflow,
        run: () => {
          setPipelineId(p.id)
          setView('studio')
        },
      })),
      ...agents.map((a) => ({ id: `agent:${a.id}`, group: 'Agents', label: a.name, hint: a.role, icon: Bot, run: () => focusAgent(a.id) })),
      { id: 'inbox', group: 'Aller à', label: 'Validations en attente', icon: Inbox, run: () => useInbox.getState().setOpen(true) },
      { id: 'guide', group: 'Aide', label: 'Afficher le guide de premiers pas', icon: Rocket, run: () => useOnboarding.getState().reopen() },
      { id: 'theme', group: 'Affichage', label: theme === 'dark' ? 'Passer au thème clair' : 'Passer au thème sombre', icon: theme === 'dark' ? Sun : Moon, run: () => setTheme(theme === 'dark' ? 'light' : 'dark') },
      { id: 'density', group: 'Affichage', label: density === 'compact' ? 'Densité confortable' : 'Densité compacte', icon: Rows3, run: () => setDensity(density === 'compact' ? 'comfortable' : 'compact') },
    ],
    [agents, pipelines, theme, density, setView, setPipelineId, focusAgent, setTheme, setDensity],
  )

  const q = fold(query.trim())
  const shown = q ? commands.filter((c) => fold(`${c.label} ${c.hint ?? ''} ${c.group}`).includes(q)) : commands
  const active = Math.min(index, Math.max(0, shown.length - 1))

  useEffect(() => {
    list.current?.querySelector('[data-active=true]')?.scrollIntoView({ block: 'nearest' })
  }, [active, query])

  if (!open) return null
  const run = (c: Command | undefined) => {
    if (!c) return
    setOpen(false)
    c.run()
  }

  return (
    <div className="fixed inset-0 z-[90] flex items-start justify-center bg-black/50 pt-[14vh]" onMouseDown={() => setOpen(false)}>
      <div className="w-[min(36rem,92vw)] overflow-hidden rounded-xl border bg-popover text-popover-foreground shadow-2xl" onMouseDown={(e) => e.stopPropagation()} role="dialog" aria-label="Palette de commandes">
        <div className="flex items-center gap-2 border-b px-3">
          <Search className="size-4 shrink-0 text-muted-foreground" />
          <input
            ref={input}
            value={query}
            placeholder="Rechercher une vue, un pipeline, un agent…"
            className="h-11 flex-1 bg-transparent text-sm outline-none placeholder:text-muted-foreground"
            onChange={(e) => {
              setQuery(e.target.value)
              setIndex(0)
            }}
            onKeyDown={(e) => {
              if (e.key === 'ArrowDown') {
                e.preventDefault()
                setIndex(Math.min(active + 1, shown.length - 1))
              } else if (e.key === 'ArrowUp') {
                e.preventDefault()
                setIndex(Math.max(active - 1, 0))
              } else if (e.key === 'Enter') {
                e.preventDefault()
                run(shown[active])
              }
            }}
          />
          <kbd className="rounded border px-1.5 py-0.5 text-[10px] text-muted-foreground">Échap</kbd>
        </div>
        <ul ref={list} className="max-h-[50vh] overflow-y-auto p-1.5">
          {shown.length === 0 && <li className="p-3 text-sm text-muted-foreground">Aucun résultat.</li>}
          {shown.map((c, i) => {
            const Icon = c.icon
            const header = i === 0 || shown[i - 1].group !== c.group
            return (
              <li key={c.id}>
                {header && <div className="px-2 pt-2 pb-1 text-[11px] font-medium tracking-wide text-muted-foreground uppercase">{c.group}</div>}
                <button
                  type="button"
                  data-active={i === active}
                  onMouseEnter={() => setIndex(i)}
                  onClick={() => run(c)}
                  className={cn('flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-sm', i === active && 'bg-accent')}
                >
                  <Icon className="size-4 shrink-0 text-muted-foreground" />
                  <span className="min-w-0 flex-1 truncate">{c.label}</span>
                  {c.hint && <span className="shrink-0 truncate text-xs text-muted-foreground">{c.hint}</span>}
                </button>
              </li>
            )
          })}
        </ul>
      </div>
    </div>
  )
}
