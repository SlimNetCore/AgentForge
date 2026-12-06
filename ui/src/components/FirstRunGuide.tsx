import { Check, Rocket, X } from 'lucide-react'
import { useEffect, useState } from 'react'

import { Button } from '@/components/ui/button'
import { api } from '@/lib/api'
import { cn } from '@/lib/utils'
import { useAppStore } from '@/stores/app'
import { useLiveStore } from '@/stores/live'
import { useOnboarding } from '@/stores/onboarding'

/** Fournisseurs qui fonctionnent sans clé d'API. */
const KEYLESS = ['ollama', 'claude_code']
const KEYS = ['llm:anthropic', 'llm:openai', 'llm:gemini']

interface Step {
  title: string
  text: string
  action: string
  run: () => void
}

/**
 * Parcours de premier lancement : quatre étapes cochées d'après l'état réel de l'application
 * (clé enregistrée, pipeline créé, exécution lancée, suivi consulté).
 */
export function FirstRunGuide() {
  const { view, setView, agents, pipelines, requestTemplates } = useAppStore()
  const finished = useLiveStore((s) => s.finishedCount)
  const running = useLiveStore((s) => Object.keys(s.taskStatus).length)
  const { started, dismissed, monitorSeen, patch } = useOnboarding()
  const [hasKey, setHasKey] = useState<boolean | null>(null)
  const [hasRun, setHasRun] = useState<boolean | null>(null)

  // Relu à chaque changement de vue : une clé vient peut-être d'être saisie dans les réglages.
  useEffect(() => {
    if (dismissed) return
    void Promise.all(KEYS.map((k) => api.secretExists(k).catch(() => false))).then((r) => setHasKey(r.some(Boolean)))
    void api
      .taskList(1)
      .then((t) => setHasRun(t.length > 0))
      .catch(() => setHasRun(false))
  }, [dismissed, view, finished, running])

  const model = hasKey === true || agents.some((a) => KEYLESS.includes(a.provider))
  const done = [model, pipelines.length > 0, hasRun === true, monitorSeen]
  const ready = hasKey !== null && hasRun !== null

  useEffect(() => {
    if (!ready || dismissed) return
    // Installation déjà utilisée (mise à jour) : le guide ne s'impose pas.
    if (!started) return patch(model && pipelines.length > 0 && hasRun ? { started: true, dismissed: true } : { started: true })
    if (view === 'monitor' && hasRun && !monitorSeen) patch({ monitorSeen: true })
  }, [ready, dismissed, started, model, pipelines.length, hasRun, view, monitorSeen, patch])

  if (dismissed || !ready || !started) return null

  const steps: Step[] = [
    {
      title: 'Connecter un modèle',
      text: 'Enregistrez une clé d’API (Anthropic, OpenAI ou Gemini) dans les réglages. Elle reste dans le coffre de cette machine. Ollama et Claude Code fonctionnent sans clé.',
      action: 'Ouvrir les réglages',
      run: () => setView('settings'),
    },
    {
      title: 'Créer un pipeline',
      text: 'Partez d’un modèle prêt à l’emploi : il crée les agents, leurs outils et leurs liens. Tout reste modifiable ensuite.',
      action: 'Choisir un modèle',
      run: () => requestTemplates(true),
    },
    {
      title: 'Lancer une exécution',
      text: 'Dans le Studio, cliquez sur « Lancer » et décrivez la tâche en une phrase. Les nœuds s’animent pendant que les agents travaillent.',
      action: 'Ouvrir le Studio',
      run: () => setView('studio'),
    },
    {
      title: 'Lire le suivi',
      text: 'Le suivi garde chaque exécution : ce que chaque agent a reçu, répondu et coûté, avec la frise et la vue en cascade.',
      action: 'Ouvrir le suivi',
      run: () => setView('monitor'),
    },
  ]
  const current = done.findIndex((d) => !d)
  const count = done.filter(Boolean).length

  return (
    <section data-testid="first-run-guide" aria-label="Premiers pas" className="grid gap-2 border-b bg-accent/40 px-4 py-2.5 text-sm">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
        <span className="flex items-center gap-1.5 font-medium">
          <Rocket className="size-4" /> Premiers pas
        </span>
        <span className="text-xs text-muted-foreground tabular-nums">{count}/4</span>
        <ol className="flex flex-1 flex-wrap items-center gap-x-1 gap-y-1">
          {steps.map((s, i) => (
            <li key={s.title} className="flex items-center gap-1">
              {i > 0 && <span aria-hidden className="mx-1 h-px w-4 bg-border" />}
              <span
                data-state={done[i] ? 'done' : i === current ? 'current' : 'todo'}
                aria-current={i === current ? 'step' : undefined}
                className={cn(
                  'flex items-center gap-1.5 rounded-full border px-2 py-0.5 text-xs',
                  done[i] && 'border-transparent text-muted-foreground',
                  i === current && 'border-primary bg-background font-medium',
                  !done[i] && i !== current && 'text-muted-foreground',
                )}
              >
                <span
                  className={cn(
                    'flex size-4 items-center justify-center rounded-full text-[10px] tabular-nums',
                    done[i] ? 'bg-emerald-500/20 text-emerald-600 dark:text-emerald-400' : 'bg-muted',
                  )}
                >
                  {done[i] ? <Check className="size-3" /> : i + 1}
                </span>
                {s.title}
                {done[i] && <span className="sr-only"> (fait)</span>}
              </span>
            </li>
          ))}
        </ol>
        <button
          type="button"
          title="Masquer le guide (il reste disponible dans la palette, Ctrl+K)"
          aria-label="Masquer le guide"
          onClick={() => patch({ dismissed: true })}
          className="rounded p-1 text-muted-foreground hover:bg-accent hover:text-foreground"
        >
          <X className="size-4" />
        </button>
      </div>
      {current >= 0 ? (
        <div className="flex flex-wrap items-center gap-3">
          <p className="min-w-0 flex-1 text-xs text-muted-foreground">{steps[current].text}</p>
          <Button size="sm" data-testid="first-run-action" onClick={steps[current].run}>
            {steps[current].action}
          </Button>
        </div>
      ) : (
        <div className="flex flex-wrap items-center gap-3">
          <p className="min-w-0 flex-1 text-xs text-muted-foreground">
            Tout est en place. Pour aller plus loin : déclencheurs, jeux de tests et garde-fous se règlent depuis le Studio.
          </p>
          <Button size="sm" onClick={() => patch({ dismissed: true })}>
            Terminer
          </Button>
        </div>
      )}
    </section>
  )
}
