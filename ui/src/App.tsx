import { Activity, BookOpen, LayoutDashboard, Settings, Workflow } from 'lucide-react'
import { useEffect, useState } from 'react'

import { KnowledgeView } from '@/components/chat/KnowledgeView'
import { MonitorView } from '@/components/dashboard/MonitorView'
import { DashboardView } from '@/components/dashboard/DashboardView'
import { SettingsView } from '@/components/settings/SettingsView'
import { StudioView } from '@/components/studio/StudioView'
import { errorMessage } from '@/lib/api'
import { cn } from '@/lib/utils'
import { useAppStore, type View } from '@/stores/app'
import { startLiveListener } from '@/stores/live'

const NAV: { view: View; label: string; icon: typeof Workflow }[] = [
  { view: 'studio', label: 'Studio', icon: Workflow },
  { view: 'dashboard', label: 'Dashboard', icon: LayoutDashboard },
  { view: 'monitor', label: 'Suivi des agents', icon: Activity },
  { view: 'knowledge', label: 'Connaissance & Chat', icon: BookOpen },
  { view: 'settings', label: 'Connecteurs & Paramètres', icon: Settings },
]

export default function App() {
  const { view, setView, refreshAgents, refreshPipelines } = useAppStore()
  const [error, setError] = useState<string | null>(null)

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

  return (
    <div className="flex h-screen bg-background text-foreground">
      <nav className="flex w-56 shrink-0 flex-col gap-1 border-r p-3">
        <div className="mb-3 px-2 text-lg font-semibold tracking-tight">AgentForge</div>
        {NAV.map(({ view: v, label, icon: Icon }) => (
          <button
            key={v}
            type="button"
            onClick={() => setView(v)}
            className={cn(
              'flex items-center gap-2 rounded-lg px-2.5 py-2 text-left text-sm transition-colors hover:bg-accent',
              view === v && 'bg-accent font-medium',
            )}
          >
            <Icon className="size-4 shrink-0" />
            {label}
          </button>
        ))}
      </nav>
      <main className="flex min-w-0 flex-1 flex-col">
        {error && <p className="border-b bg-destructive/10 px-4 py-2 text-sm text-destructive">{error}</p>}
        <div className="min-h-0 flex-1">
          {view === 'studio' && <StudioView />}
          {view === 'dashboard' && <DashboardView />}
          {view === 'monitor' && <MonitorView />}
          {view === 'knowledge' && <KnowledgeView />}
          {view === 'settings' && <SettingsView />}
        </div>
      </main>
    </div>
  )
}
