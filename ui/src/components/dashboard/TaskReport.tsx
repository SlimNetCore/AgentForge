import { createPortal } from 'react-dom'

import { RichText } from '@/components/RichText'
import type { ProducedFile } from '@/components/FilePreview'
import type { Task } from '@/lib/types'
import type { Turn } from './TaskDetail'

const dur = (ms: number) => (ms < 60_000 ? `${Math.max(1, Math.round(ms / 1000))} s` : `${Math.floor(ms / 60_000)} min ${Math.round((ms % 60_000) / 1000)} s`)
const day = (iso: string) => new Date(iso).toLocaleString('fr-FR', { dateStyle: 'long', timeStyle: 'short' })

/**
 * Rapport global d'une exécution, visible uniquement à l'impression (voir `#print-report` dans index.css) :
 * le bouton « Imprimer le rapport » appelle `window.print()`, qui permet aussi d'enregistrer en PDF.
 */
export function TaskReport({
  task,
  pipeline,
  turns,
  files,
  result,
  nameOf,
  summary,
}: {
  task: Task
  pipeline: string
  turns: Turn[]
  files: ProducedFile[]
  result: string
  nameOf: (id: string) => string
  summary: string
}) {
  // Un agent repassé plusieurs fois (boucle de revue) : chaque passage est listé, dans l'ordre d'exécution.
  const written = new Map<string, string>()
  for (const t of turns)
    for (const s of t.steps) {
      if (s.kind !== 'tool_call' || !/write|edit|create/i.test(s.name ?? '')) continue
      try {
        const p = (JSON.parse(s.content) as { path?: string }).path
        if (p) written.set(p, nameOf(t.agentId))
      } catch {
        // Arguments illisibles : rien à lister.
      }
    }
  return createPortal(
    <div id="print-report">
      <h1>Rapport d’exécution : {task.title}</h1>
      <p className="meta">
        Pipeline « {pipeline} » · lancé le {day(task.created_at)}
        {task.external_ref ? ` · ${task.external_ref}` : ''}
        <br />
        {summary}
      </p>

      <h2>Synthèse par agent</h2>
      <table>
        <thead>
          <tr>
            <th>#</th>
            <th>Agent</th>
            <th>Durée</th>
            <th>Outils</th>
            <th>Erreurs</th>
            <th>Jetons</th>
          </tr>
        </thead>
        <tbody>
          {turns.map((t) => (
            <tr key={t.key}>
              <td>{t.n}</td>
              <td>{nameOf(t.agentId)}</td>
              <td>{dur(t.end - t.start)}</td>
              <td>{t.toolCalls}</td>
              <td>{t.errors}</td>
              <td>{(t.usage.tokensIn + t.usage.tokensOut).toLocaleString('fr-FR')}</td>
            </tr>
          ))}
        </tbody>
      </table>

      {(written.size > 0 || files.length > 0) && (
        <>
          <h2>Fichiers écrits ou produits</h2>
          <ul>
            {[...written].map(([path, agent]) => (
              <li key={path}>
                <code>{path}</code> ({agent})
              </li>
            ))}
            {files.filter((f) => !written.has(f.path)).map((f) => (
              <li key={f.path}>
                <code>{f.path}</code> ({f.kind === 'pdf' ? 'PDF' : 'image'})
              </li>
            ))}
          </ul>
        </>
      )}

      {result.trim() && (
        <>
          <h2>Résultat final</h2>
          <RichText text={result} />
        </>
      )}

      <h2>Travaux de chaque agent</h2>
      {turns.map((t) => (
        <section key={t.key}>
          <h3>
            {t.n}. {nameOf(t.agentId)}
          </h3>
          <RichText text={t.output} empty="Aucune réponse écrite pour ce passage." />
        </section>
      ))}
    </div>,
    document.body,
  )
}
