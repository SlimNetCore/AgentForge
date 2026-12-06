import { Activity, BookOpen, Hammer, Command, History, LayoutDashboard, Moon, PanelLeftClose, PanelLeftOpen, Settings, Sun, Workflow } from 'lucide-react'
import { useEffect, useState } from 'react'

import { AssistantView } from '@/components/assistant/AssistantView'
import { KnowledgeView } from '@/components/chat/KnowledgeView'
import { MonitorView } from '@/components/dashboard/MonitorView'
import { DashboardView } from '@/components/dashboard/DashboardView'
import { SettingsView } from '@/components/settings/SettingsView'
import { StudioView } from '@/components/studio/StudioView'
import { CommandPalette } from '@/components/CommandPalette'
import { FirstRunGuide } from '@/components/FirstRunGuide'
import { InboxButton, InboxDialog } from '@/components/Inbox'
import { AccountMenu } from '@/components/team/AccountMenu'
import { ActivityView } from '@/components/team/ActivityView'
import { ROLE_LABELS, useCan, useSession } from '@/stores/session'
import { announce } from '@/stores/presence'
import { SystemBanner } from '@/components/SystemBanner'
import { Toaster } from '@/components/Toaster'
import { errorMessage } from '@/lib/api'
import { usePrefs } from '@/stores/prefs'
import { cn } from '@/lib/utils'
import { useAppStore, type View } from '@/stores/app'
import { startLiveListener } from '@/stores/live'

const NAV: { view: View; label: string; icon: typeof Workflow; team?: boolean }[] = [
  { view: 'studio', label: 'Studio', icon: Workflow },
  { view: 'dashboard', label: 'Dashboard', icon: LayoutDashboard },
  { view: 'monitor', label: 'Suivi des agents', icon: Activity },
  { view: 'assistant', label: 'Assistant', icon: Hammer },
  { view: 'knowledge', label: 'Connaissance & Chat', icon: BookOpen },
  { view: 'activity', label: 'Activité', icon: History, team: true },
  { view: 'settings', label: 'Connecteurs & Paramètres', icon: Settings },
]

export default function App() {
  const { view, setView, refreshAgents, refreshPipelines } = useAppStore()
  const [error, setError] = useState<string | null>(null)
  const { theme, setTheme } = usePrefs()
  const navCollapsed = usePrefs((p) => p.collapsed.nav)
  const canEdit = useCan('edit')
  const canRun = useCan('run')
  const role = useSession((s) => s.user?.role)
  const team = useSession((s) => s.serverUrl !== null)
  const togglePanel = usePrefs((p) => p.togglePanel)
  // Réduit par choix, ou d'office sur une fenêtre étroite.
  const wide = navCollapsed ? 'hidden' : 'max-lg:hidden'
  const narrow = navCollapsed ? '' : 'lg:hidden'

  useEffect(() => {
    // Le montage peut être rejoué (StrictMode) : on se désabonne même si `listen` n'a pas encore répondu.
    let cancelled = false
    let stop: (() => void) | undefined
    void startLiveListener().then((u) => {
      if (cancelled) u()
      else stop = u
    })
    Promise.all([refreshAgents(), refreshPipelines()]).catch((e) => setError(errorMessage(e)))
    return () => {
      cancelled = true
      stop?.()
    }
  }, [refreshAgents, refreshPipelines])

  // Espace d'équipe : les collègues voient sur quelle vue et quel pipeline je me trouve.
  const openPipeline = useAppStore((s) => s.pipelineId)
  useEffect(() => announce({ view, pipeline: view === 'studio' ? openPipeline : null }), [view, openPipeline])

  return (
    <div className="flex h-screen bg-background text-foreground">
      <nav data-collapsed={navCollapsed} className={cn('flex w-14 shrink-0 flex-col gap-1 border-r p-2 transition-[width] duration-150', !navCollapsed && 'lg:w-56 lg:p-3')}>
        <div className={cn('mb-3 px-2 text-lg font-semibold tracking-tight', navCollapsed ? 'text-center' : 'max-lg:text-center')}>
          <span className={wide}>AgentForge</span>
          <span className={narrow}>AF</span>
        </div>
        {NAV.filter((n) => !n.team || team).map(({ view: v, label, icon: Icon }) => (
          <button
            key={v}
            type="button"
            onClick={() => setView(v)}
            title={label}
            className={cn(
              'flex items-center gap-2 rounded-lg px-2.5 py-2 text-left text-sm transition-colors hover:bg-accent',
              view === v && 'bg-accent font-medium',
            )}
          >
            <Icon className="size-4 shrink-0" />
            <span className={cn('truncate', wide)}>{label}</span>
          </button>
        ))}
        <InboxButton wide={wide} />
        <div className="mt-auto flex flex-col gap-1">
          <AccountMenu wide={wide} />
          <button
            type="button"
            title="Palette de commandes (Ctrl+K)"
            onClick={() => window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true }))}
            className="flex items-center gap-2 rounded-lg px-2.5 py-2 text-left text-sm text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
          >
            <Command className="size-4 shrink-0" />
            <span className={cn('flex-1 truncate', wide)}>Rechercher</span>
            <kbd className={cn('rounded border px-1 text-[10px]', wide)}>Ctrl K</kbd>
          </button>
          <button
            type="button"
            title={theme === 'dark' ? 'Passer au thème clair' : 'Passer au thème sombre'}
            onClick={() => setTheme(theme === 'dark' ? 'light' : 'dark')}
            className="flex items-center gap-2 rounded-lg px-2.5 py-2 text-left text-sm text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
          >
            {theme === 'dark' ? <Sun className="size-4 shrink-0" /> : <Moon className="size-4 shrink-0" />}
            <span className={cn('truncate', wide)}>{theme === 'dark' ? 'Thème clair' : 'Thème sombre'}</span>
          </button>
          <button
            type="button"
            aria-expanded={!navCollapsed}
            title={navCollapsed ? 'Épingler le menu (afficher les libellés)' : 'Réduire le menu'}
            onClick={() => togglePanel('nav')}
            className="flex items-center gap-2 rounded-lg px-2.5 py-2 text-left text-sm text-muted-foreground transition-colors hover:bg-accent hover:text-foreground max-lg:hidden"
          >
            {navCollapsed ? <PanelLeftOpen className="size-4 shrink-0" /> : <PanelLeftClose className="size-4 shrink-0" />}
            <span className={cn('truncate', wide)}>Réduire le menu</span>
          </button>
        </div>
      </nav>
      <CommandPalette />
      <InboxDialog />
      <Toaster />
      <main className="flex min-w-0 flex-1 flex-col">
        <SystemBanner />
        {!canEdit && (
          <p data-testid="team-readonly" className="border-b bg-muted px-4 py-1.5 text-xs text-muted-foreground">
            {role ? ROLE_LABELS[role] : ''} : {canRun ? 'vous pouvez lancer et suivre les exécutions, pas modifier les agents ni les pipelines.' : 'vous consultez cet espace en lecture seule.'}
          </p>
        )}
        <FirstRunGuide />
        {error && <p className="border-b bg-destructive/10 px-4 py-2 text-sm text-destructive">{error}</p>}
        <div className="min-h-0 flex-1">
          {view === 'studio' && <StudioView />}
          {view === 'dashboard' && <DashboardView />}
          {view === 'monitor' && <MonitorView />}
          {view === 'assistant' && <AssistantView />}
          {view === 'knowledge' && <KnowledgeView />}
          {view === 'activity' && team && <ActivityView />}
          {view === 'settings' && <SettingsView />}
        </div>
      </main>
    </div>
  )
}
