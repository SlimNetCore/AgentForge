import { ClipboardCheck, Play, Trash2, TrendingDown, TrendingUp } from 'lucide-react'
import { useEffect, useMemo, useRef, useState } from 'react'

import { SimpleSelect } from '@/components/SimpleSelect'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import { api, errorMessage } from '@/lib/api'
import { compareRuns, versionTag, type CaseResult, type EvalRun, type Trend } from '@/lib/evalRuns'
import { SERVER_PROVIDERS } from '@/lib/providers'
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
interface EvalConfig {
  cases: EvalCase[]
  judge: { provider: LlmProvider; model: string }
  /** Moyenne minimale (sur 10) pour que la campagne soit déclarée conforme. */
  threshold?: number
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))
const scoreColor = (s: number | null) => (s === null ? 'text-muted-foreground' : s >= 7 ? 'text-state-success' : s >= 4 ? 'text-state-waiting' : 'text-state-error')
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
    void api.settingsGet<EvalConfig>(cfgKey).then((v) => v && setCfg({ cases: v.cases ?? [], judge: v.judge ?? { provider: 'anthropic', model: 'claude-sonnet-5-5' }, threshold: v.threshold }))
    void api.settingsGet<{ runs?: EvalRun[] }>(runsKey).then((v) => setRuns(v?.runs ?? []))
  }, [open, cfgKey, runsKey])

  const setCase = (i: number, patch: Partial<EvalCase>) => setCfg({ ...cfg, cases: cfg.cases.map((c, k) => (k === i ? { ...c, ...patch } : c)) })
  const save = () => api.settingsSet(cfgKey, cfg)

  const runCase = async (c: EvalCase): Promise<CaseResult> => {
    const task = await api.pipelineRun(pipeline.id, `Éval · ${c.name || 'cas'}`, c.input)
    const base = { case_id: c.id, case: c.name, task_id: task.id }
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
      return { ...base, status: 'timeout', score: 0, detail: stop.current ? 'Évaluation interrompue.' : 'Délai dépassé (validation humaine en attente ?).' }
    }
    if (done.status !== 'succeeded') return { ...base, status: done.status as CaseResult['status'], score: 0, detail: done.error ?? 'Exécution non réussie.' }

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
    return { ...base, status: 'succeeded', score, detail: notes.join(' · ') }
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
      // Version du pipeline évaluée : celle notée par la première exécution de la campagne.
      const first = results.find((x) => x.task_id)?.task_id
      const v = first ? await api.taskVersion(first).catch(() => null) : null
      const version = v ? { id: v.version_id, number: v.number, label: v.label } : undefined
      const next: EvalRun[] = [{ at: new Date().toISOString(), average, results, version }, ...runs].slice(0, 30)
      setRuns(next)
      await api.settingsSet(runsKey, { runs: next })
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setProgress(null)
    }
  }

  const latestRun = runs[0]
  const latest = latestRun?.average ?? null
  const threshold = cfg.threshold ?? 7
  // Référence de la comparaison : par défaut la dernière campagne d'une AUTRE version, sinon la précédente.
  const [baselineAt, setBaselineAt] = useState<string | null>(null)
  const baseline = useMemo(() => {
    const others = runs.slice(1)
    return others.find((r) => r.at === baselineAt) ?? others.find((r) => r.version?.id !== latestRun?.version?.id) ?? others[0]
  }, [runs, baselineAt, latestRun])
  const compared = useMemo(() => (latestRun ? compareRuns(latestRun, baseline) : []), [latestRun, baseline])
  const regressions = compared.filter((c) => c.trend === 'regression').length
  const improvements = compared.filter((c) => c.trend === 'improvement').length
  const shown: { result: CaseResult; trend?: Trend; delta?: number; before?: CaseResult }[] = progress ? live.map((result) => ({ result })) : compared
  const previous = baseline?.average ?? null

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
              <SimpleSelect<LlmProvider> value={cfg.judge.provider} onChange={(provider) => setCfg({ ...cfg, judge: { ...cfg.judge, provider } })} options={SERVER_PROVIDERS} />
            </div>
            <div className="grid gap-1.5">
              <Label>Modèle du juge (note les critères rédigés)</Label>
              <ModelPicker provider={cfg.judge.provider} value={cfg.judge.model} onChange={(model) => setCfg({ ...cfg, judge: { ...cfg.judge, model } })} />
            </div>
          </div>

          <label className="flex flex-wrap items-center gap-2 text-sm">
            Seuil de conformité
            <Input type="number" min={0} max={10} step={0.5} className="h-8 w-20" aria-label="Seuil de conformité" value={threshold} onChange={(e) => setCfg({ ...cfg, threshold: Math.min(10, Math.max(0, Number(e.target.value) || 0)) })} />
            <span className="text-xs text-muted-foreground">/10 — chaque campagne est rattachée à la version du pipeline qu’elle évalue et comparée à la dernière campagne d’une autre version : un cas qui perd {1} point ou plus, ou qui échoue, est une régression.</span>
          </label>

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
                <span className="text-sm text-state-waiting">{progress}</span>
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
                  <span className="mr-2 rounded bg-muted px-1.5 py-0.5 text-xs">{versionTag(latestRun)}</span>
                  Moyenne : <b className={scoreColor(latest)}>{fmt(latest)}/10</b>
                  {previous !== null && baseline && (
                    <span className={cn('ml-2', latest >= previous ? 'text-state-success' : 'text-state-error')}>
                      {latest >= previous ? '▲' : '▼'} {Math.abs(latest - previous).toFixed(1)} par rapport à {versionTag(baseline)}
                    </span>
                  )}
                </div>
              )}
              {!progress && latestRun && (
                <div
                  data-testid="eval-verdict"
                  className={cn('flex flex-wrap items-center gap-x-3 gap-y-1 rounded-md border p-2 text-sm', regressions > 0 || (latest !== null && latest < threshold) ? 'border-state-error/50 bg-state-error/5' : 'border-state-success/40 bg-state-success/5')}
                >
                  <b>{regressions > 0 ? `${regressions} régression${regressions > 1 ? 's' : ''}` : latest !== null && latest < threshold ? 'Sous le seuil' : baseline ? 'Aucune régression' : 'Première campagne'}</b>
                  {improvements > 0 && <span className="text-state-success">{improvements} amélioration{improvements > 1 ? 's' : ''}</span>}
                  {latest !== null && <span className="text-xs text-muted-foreground">Seuil {threshold}/10 : {latest >= threshold ? 'atteint' : 'non atteint'}</span>}
                  {runs.length > 2 && (
                    <label className="ml-auto flex items-center gap-1.5 text-xs text-muted-foreground">
                      Comparer à
                      <select className="h-7 rounded-md border bg-background px-1.5 text-xs text-foreground" aria-label="Campagne de référence" value={baseline?.at ?? ''} onChange={(e) => setBaselineAt(e.target.value)}>
                        {runs.slice(1).map((r) => (
                          <option key={r.at} value={r.at}>
                            {versionTag(r)} — {new Date(r.at).toLocaleString('fr-FR', { day: '2-digit', month: '2-digit', hour: '2-digit', minute: '2-digit' })} — {fmt(r.average)}
                          </option>
                        ))}
                      </select>
                    </label>
                  )}
                </div>
              )}
              <table className="w-full text-sm">
                <thead className="text-left text-xs text-muted-foreground">
                  <tr>
                    <th className="pb-1 font-medium">Cas</th>
                    <th className="pb-1 font-medium">Note</th>
                    <th className="pb-1 font-medium">Évolution</th>
                    <th className="pb-1 font-medium">Détail</th>
                  </tr>
                </thead>
                <tbody>
                  {shown.map(({ result: r, trend, delta, before }, i) => (
                    <tr key={i} className={cn('border-t align-top', trend === 'regression' && 'bg-state-error/5')}>
                      <td className="py-1.5 pr-3">{r.case || 'sans nom'}</td>
                      <td className={cn('py-1.5 pr-3 font-medium whitespace-nowrap', scoreColor(r.score))}>{fmt(r.score)}{r.score !== null && '/10'}</td>
                      <td className="py-1.5 pr-3 text-xs whitespace-nowrap">
                        {trend === 'regression' && (
                          <span className="flex items-center gap-1 text-state-error" title={`Avant : ${fmt(before?.score ?? null)}`}>
                            <TrendingDown className="size-3.5" /> {delta ? delta.toFixed(1) : 'échec'}
                          </span>
                        )}
                        {trend === 'improvement' && (
                          <span className="flex items-center gap-1 text-state-success" title={`Avant : ${fmt(before?.score ?? null)}`}>
                            <TrendingUp className="size-3.5" /> {delta ? `+${delta.toFixed(1)}` : 'réparé'}
                          </span>
                        )}
                        {trend === 'same' && <span className="text-muted-foreground">stable</span>}
                        {trend === 'new' && <span className="text-muted-foreground">nouveau</span>}
                      </td>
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
                      {r.version && <span className="mr-1 rounded bg-muted px-1">{versionTag(r)}</span>}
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
