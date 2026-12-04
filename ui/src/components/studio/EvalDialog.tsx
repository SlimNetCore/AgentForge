import { ClipboardCheck, Play, Trash2 } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'

import { SimpleSelect } from '@/components/SimpleSelect'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import { api, errorMessage } from '@/lib/api'
import type { LlmProvider, Pipeline, Task } from '@/lib/types'
import { cn } from '@/lib/utils'

import { ModelPicker } from './ModelPicker'

interface EvalCase {
  id: string
  name: string
  input: string
  /** Mots ou expressions attendus dans la sortie, séparés par des virgules. */
  must_contain?: string
  /** Critères rédigés, notés par le modèle juge. */
  criteria?: string
}
interface CaseResult {
  case: string
  status: 'succeeded' | 'failed' | 'cancelled' | 'timeout'
  /** Note sur 10 ; `null` si rien ne permettait de noter. */
  score: number | null
  detail: string
}
interface EvalRun {
  at: string
  average: number | null
  results: CaseResult[]
}
interface EvalConfig {
  cases: EvalCase[]
  judge: { provider: LlmProvider; model: string }
}

const PROVIDERS = [
  { value: 'anthropic' as const, label: 'Anthropic' },
  { value: 'openai' as const, label: 'OpenAI' },
  { value: 'ollama' as const, label: 'Ollama (local)' },
]
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))
const scoreColor = (s: number | null) => (s === null ? 'text-muted-foreground' : s >= 7 ? 'text-emerald-400' : s >= 4 ? 'text-amber-300' : 'text-red-400')
const fmt = (s: number | null) => (s === null ? '—' : s.toFixed(1))

const outputOf = (t: Task): string => {
  const outputs = (t.output as { outputs?: Record<string, string> } | null)?.outputs
  return outputs ? Object.values(outputs).join('\n\n') : ''
}

/** Jeu d'essais d'un pipeline : rejoué à la demande, noté (mots attendus + modèle juge), avec historique des moyennes. */
export function EvalDialog({ pipeline }: { pipeline: Pipeline }) {
  const [open, setOpen] = useState(false)
  const [cfg, setCfg] = useState<EvalConfig>({ cases: [], judge: { provider: 'anthropic', model: 'claude-sonnet-5-5' } })
  const [runs, setRuns] = useState<EvalRun[]>([])
  const [progress, setProgress] = useState<string | null>(null)
  const [live, setLive] = useState<CaseResult[]>([])
  const [error, setError] = useState<string | null>(null)
  const stop = useRef(false)

  const cfgKey = `eval:${pipeline.id}`
  const runsKey = `eval_runs:${pipeline.id}`
  useEffect(() => {
    if (!open) return
    void api.settingsGet<EvalConfig>(cfgKey).then((v) => v && setCfg({ cases: v.cases ?? [], judge: v.judge ?? { provider: 'anthropic', model: 'claude-sonnet-5-5' } }))
    void api.settingsGet<{ runs?: EvalRun[] }>(runsKey).then((v) => setRuns(v?.runs ?? []))
  }, [open, cfgKey, runsKey])

  const setCase = (i: number, patch: Partial<EvalCase>) => setCfg({ ...cfg, cases: cfg.cases.map((c, k) => (k === i ? { ...c, ...patch } : c)) })
  const save = () => api.settingsSet(cfgKey, cfg)

  const runCase = async (c: EvalCase): Promise<CaseResult> => {
    const task = await api.pipelineRun(pipeline.id, `Éval · ${c.name || 'cas'}`, c.input)
    // Attente de la fin (30 min au plus), en relisant l'état de la tâche.
    let done: Task | undefined
    for (let i = 0; i < 900 && !stop.current; i++) {
      await sleep(2000)
      const t = (await api.taskList(100)).find((x) => x.id === task.id)
      if (t && t.status !== 'running' && t.status !== 'pending') {
        done = t
        break
      }
    }
    if (!done) {
      await api.taskCancel(task.id).catch(() => undefined)
      return { case: c.name, status: 'timeout', score: 0, detail: stop.current ? 'Évaluation interrompue.' : 'Délai dépassé (validation humaine en attente ?).' }
    }
    if (done.status !== 'succeeded') return { case: c.name, status: done.status as CaseResult['status'], score: 0, detail: done.error ?? 'Exécution non réussie.' }

    const output = outputOf(done)
    const notes: string[] = []
    let score: number | null = null
    const wanted = (c.must_contain ?? '').split(',').map((w) => w.trim()).filter(Boolean)
    if (wanted.length > 0) {
      const missing = wanted.filter((w) => !output.toLowerCase().includes(w.toLowerCase()))
      score = (10 * (wanted.length - missing.length)) / wanted.length
      notes.push(missing.length ? `Absent : ${missing.join(', ')}` : 'Tous les termes attendus sont présents.')
    }
    if ((c.criteria ?? '').trim()) {
      try {
        const j = await api.evalJudge(cfg.judge.provider, cfg.judge.model, c.input, output, c.criteria ?? '')
        // Les termes attendus plafonnent la note du juge : une réponse bien notée mais incomplète reste incomplète.
        score = score === null ? j.score : Math.min(score, j.score)
        notes.push(`Juge ${j.score.toFixed(1)}/10 : ${j.reason}`)
      } catch (e) {
        notes.push(`Juge indisponible : ${errorMessage(e)}`)
      }
    }
    if (score === null) notes.push('Aucun critère : seule la réussite de l’exécution est vérifiée.')
    return { case: c.name, status: 'succeeded', score, detail: notes.join(' · ') }
  }

  const runAll = async () => {
    setError(null)
    stop.current = false
    setLive([])
    try {
      await save()
      const results: CaseResult[] = []
      for (const [i, c] of cfg.cases.entries()) {
        if (stop.current) break
        setProgress(`Cas ${i + 1}/${cfg.cases.length} : ${c.name || 'sans nom'}…`)
        results.push(await runCase(c))
        setLive([...results])
      }
      const scored = results.filter((r) => r.score !== null)
      const average = scored.length ? scored.reduce((s, r) => s + (r.score ?? 0), 0) / scored.length : null
      const next = [{ at: new Date().toISOString(), average, results }, ...runs].slice(0, 20)
      setRuns(next)
      await api.settingsSet(runsKey, { runs: next })
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setProgress(null)
    }
  }

  const shown = progress ? live : (runs[0]?.results ?? [])
  const previous = runs[1]?.average ?? null
  const latest = runs[0]?.average ?? null

  return (
    <>
      <Button size="sm" variant="outline" onClick={() => setOpen(true)}>
        <ClipboardCheck className="size-3.5" /> Évaluer
      </Button>
      <Dialog open={open} onOpenChange={(o) => (progress ? undefined : setOpen(o))}>
        <DialogContent className="flex max-h-[92vh] w-[96vw] flex-col gap-3 overflow-y-auto sm:max-w-5xl">
          <DialogHeader>
            <DialogTitle>Évaluation — {pipeline.name}</DialogTitle>
            <DialogDescription>
              Un jeu d’essais à rejouer après chaque changement de prompt ou de modèle. Chaque cas lance une vraie exécution du pipeline (jetons consommés). Les liens « Validation » bloquent l’évaluation : retirez-les ou validez à la main.
            </DialogDescription>
          </DialogHeader>

          <div className="grid gap-3 rounded-lg border p-3 sm:grid-cols-[12rem_1fr]">
            <div className="grid gap-1.5">
              <Label>Fournisseur du juge</Label>
              <SimpleSelect<LlmProvider> value={cfg.judge.provider} onChange={(provider) => setCfg({ ...cfg, judge: { ...cfg.judge, provider } })} options={PROVIDERS} />
            </div>
            <div className="grid gap-1.5">
              <Label>Modèle du juge (note les critères rédigés)</Label>
              <ModelPicker provider={cfg.judge.provider} value={cfg.judge.model} onChange={(model) => setCfg({ ...cfg, judge: { ...cfg.judge, model } })} />
            </div>
          </div>

          <div className="grid gap-2">
            {cfg.cases.length === 0 && <p className="text-sm text-muted-foreground">Aucun cas. Ajoutez des consignes représentatives de l’usage réel.</p>}
            {cfg.cases.map((c, i) => (
              <div key={c.id} className="grid gap-2 rounded-md border p-2">
                <div className="flex gap-2">
                  <Input value={c.name} placeholder="Nom du cas" onChange={(e) => setCase(i, { name: e.target.value })} />
                  <Button variant="ghost" size="icon" title="Retirer" onClick={() => setCfg({ ...cfg, cases: cfg.cases.filter((_, k) => k !== i) })}>
                    <Trash2 className="size-4" />
                  </Button>
                </div>
                <Textarea rows={2} value={c.input} placeholder="Consigne envoyée au pipeline" onChange={(e) => setCase(i, { input: e.target.value })} />
                <div className="grid gap-2 sm:grid-cols-2">
                  <Input value={c.must_contain ?? ''} placeholder="Termes attendus dans la sortie (séparés par des virgules)" onChange={(e) => setCase(i, { must_contain: e.target.value })} />
                  <Input value={c.criteria ?? ''} placeholder="Critères pour le juge (ex. ton adapté aux enfants, sans faute)" onChange={(e) => setCase(i, { criteria: e.target.value })} />
                </div>
              </div>
            ))}
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <Button variant="outline" disabled={!!progress} onClick={() => setCfg({ ...cfg, cases: [...cfg.cases, { id: crypto.randomUUID(), name: '', input: '' }] })}>
              Ajouter un cas
            </Button>
            <Button variant="outline" disabled={!!progress} onClick={() => void save().catch((e) => setError(errorMessage(e)))}>
              Enregistrer
            </Button>
            <Button disabled={!!progress || cfg.cases.filter((c) => c.input.trim()).length === 0} onClick={() => void runAll()}>
              <Play className="size-4" /> Lancer l’évaluation ({cfg.cases.length} cas)
            </Button>
            {progress && (
              <>
                <span className="text-sm text-amber-300">{progress}</span>
                <Button size="sm" variant="destructive" onClick={() => (stop.current = true)}>
                  Interrompre
                </Button>
              </>
            )}
            {error && <span className="text-sm text-destructive">{error}</span>}
          </div>

          {(shown.length > 0 || runs.length > 0) && (
            <div className="grid gap-3">
              {!progress && latest !== null && (
                <div className="text-sm">
                  Moyenne : <b className={scoreColor(latest)}>{fmt(latest)}/10</b>
                  {previous !== null && (
                    <span className={cn('ml-2', latest >= previous ? 'text-emerald-400' : 'text-red-400')}>
                      {latest >= previous ? '▲' : '▼'} {Math.abs(latest - previous).toFixed(1)} par rapport à l’évaluation précédente
                    </span>
                  )}
                </div>
              )}
              <table className="w-full text-sm">
                <thead className="text-left text-xs text-muted-foreground">
                  <tr>
                    <th className="pb-1 font-medium">Cas</th>
                    <th className="pb-1 font-medium">Note</th>
                    <th className="pb-1 font-medium">Détail</th>
                  </tr>
                </thead>
                <tbody>
                  {shown.map((r, i) => (
                    <tr key={i} className="border-t align-top">
                      <td className="py-1.5 pr-3">{r.case || 'sans nom'}</td>
                      <td className={cn('py-1.5 pr-3 font-medium whitespace-nowrap', scoreColor(r.score))}>{fmt(r.score)}{r.score !== null && '/10'}</td>
                      <td className="py-1.5 text-xs text-muted-foreground">{r.detail}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
              {runs.length > 1 && (
                <div className="text-xs text-muted-foreground">
                  Historique :{' '}
                  {runs.map((r) => (
                    <span key={r.at} className="mr-3 inline-block">
                      {new Date(r.at).toLocaleString('fr-FR', { day: '2-digit', month: '2-digit', hour: '2-digit', minute: '2-digit' })} → <b className={scoreColor(r.average)}>{fmt(r.average)}</b>
                    </span>
                  ))}
                </div>
              )}
            </div>
          )}
        </DialogContent>
      </Dialog>
    </>
  )
}
