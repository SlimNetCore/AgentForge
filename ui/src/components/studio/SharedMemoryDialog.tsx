import { Brain, Trash2 } from 'lucide-react'
import { useCallback, useEffect, useMemo, useState } from 'react'

import { ConfirmDelete } from '@/components/ConfirmDelete'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Textarea } from '@/components/ui/textarea'
import { api, errorMessage, type PipelineMemory } from '@/lib/api'
import type { Pipeline } from '@/lib/types'
import { useLiveStore } from '@/stores/live'

/** Auteur d'une note saisie à la main. */
const HUMAN = 'Vous'

/** Mémoire partagée d'un pipeline : ce que ses agents ont noté pour toute l'équipe, à lire, corriger ou effacer. */
export function SharedMemoryDialog({ pipeline }: { pipeline: Pipeline }) {
  const [open, setOpen] = useState(false)
  const [notes, setNotes] = useState<PipelineMemory[]>([])
  const [draft, setDraft] = useState('')
  const [filter, setFilter] = useState('')
  const [error, setError] = useState<string | null>(null)
  // Une note partagée par un agent pendant une exécution apparaît sans recharger.
  const shared = useLiveStore((s) => s.steps.filter((x) => x.kind === 'shared_memory').length)

  const load = useCallback(() => {
    api.pipelineMemoryList(pipeline.id).then(setNotes).catch((e) => setError(errorMessage(e)))
  }, [pipeline.id])
  useEffect(load, [load, shared, open])

  const run = (p: Promise<unknown>) => {
    setError(null)
    p.then(load).catch((e) => setError(errorMessage(e)))
  }

  const authors = useMemo(() => [...new Set(notes.map((n) => n.author))], [notes])
  const shown = useMemo(() => {
    const q = filter.trim().toLowerCase()
    // Les plus récentes d'abord : c'est ce qu'on vient vérifier après une exécution.
    return [...notes].reverse().filter((n) => !q || n.content.toLowerCase().includes(q) || n.author.toLowerCase().includes(q))
  }, [notes, filter])

  return (
    <>
      <Button type="button" variant="outline" size="sm" onClick={() => setOpen(true)} title="Mémoire partagée par les agents de ce pipeline" data-testid="shared-memory-open">
        <Brain className="size-3.5" /> Mémoire{notes.length > 0 && ` (${notes.length})`}
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="flex max-h-[90vh] w-[95vw] flex-col gap-3 overflow-hidden sm:max-w-3xl">
          <DialogHeader>
            <DialogTitle>Mémoire partagée — {pipeline.name}</DialogTitle>
            <DialogDescription>
              Notes communes à tous les agents de ce pipeline. Un agent en écrit une avec l’outil <code>share_memory</code> quand il apprend un fait utile à ses coéquipiers ; les 40 plus récentes sont rappelées à chaque agent au début de chaque
              exécution. Corrigez ou effacez ici ce qui est faux : une note erronée serait répétée à chaque exécution.
            </DialogDescription>
          </DialogHeader>

          <div className="flex gap-2">
            <Textarea rows={2} className="text-sm" placeholder="Ajouter un fait à faire connaître à tous les agents…" aria-label="Nouvelle note partagée" value={draft} onChange={(e) => setDraft(e.target.value)} />
            <Button
              disabled={!draft.trim()}
              onClick={() => {
                run(api.pipelineMemoryAdd(pipeline.id, draft.trim()))
                setDraft('')
              }}
            >
              Ajouter
            </Button>
          </div>

          {notes.length > 0 && (
            <div className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
              <Input className="h-8 w-56 text-xs" placeholder="Filtrer (texte ou auteur)" aria-label="Filtrer les notes" value={filter} onChange={(e) => setFilter(e.target.value)} />
              <span>
                {notes.length} note{notes.length > 1 ? 's' : ''} · {authors.join(', ')}
              </span>
              <span className="ml-auto">
                <ConfirmDelete
                  title="Effacer toute la mémoire partagée ?"
                  description={`Les ${notes.length} notes de « ${pipeline.name} » seront oubliées par tous ses agents. Cette action est définitive.`}
                  onConfirm={async () => {
                    await api.pipelineMemoryClear(pipeline.id)
                    load()
                  }}
                  trigger={
                    <>
                      <Trash2 className="size-3.5" /> Tout effacer
                    </>
                  }
                  variant="outline"
                  size="sm"
                />
              </span>
            </div>
          )}

          <ul className="grid min-h-0 flex-1 gap-2 overflow-y-auto" data-testid="shared-memory-list">
            {notes.length === 0 && <li className="text-sm text-muted-foreground">Aucune note pour l’instant. Elles apparaîtront ici au fil des exécutions ; vous pouvez aussi en écrire.</li>}
            {notes.length > 0 && shown.length === 0 && <li className="text-sm text-muted-foreground">Aucune note ne correspond au filtre.</li>}
            {shown.map((n) => (
              <li key={n.id} className="rounded-md border p-2">
                <div className="mb-1 flex items-center gap-2 text-xs text-muted-foreground">
                  <span className={n.author === HUMAN ? 'rounded bg-muted px-1.5 py-0.5' : 'rounded bg-teal-500/15 px-1.5 py-0.5 text-teal-300'}>{n.author}</span>
                  <span>{new Date(n.created_at).toLocaleString('fr-FR')}</span>
                  {n.task_id && <span title={`Exécution ${n.task_id}`}>· pendant une exécution</span>}
                  <Button variant="ghost" size="icon" className="ml-auto size-7" title="Oublier cette note" onClick={() => run(api.pipelineMemoryDelete(n.id))}>
                    <Trash2 className="size-3.5" />
                  </Button>
                </div>
                <Textarea
                  key={n.content}
                  rows={Math.min(4, Math.max(1, Math.ceil(n.content.length / 90)))}
                  defaultValue={n.content}
                  aria-label="Contenu de la note"
                  className="min-h-0 text-sm"
                  onBlur={(e) => {
                    const v = e.target.value.trim()
                    if (v && v !== n.content) run(api.pipelineMemoryUpdate(n.id, v))
                  }}
                />
              </li>
            ))}
          </ul>
          {error && <p className="text-sm text-destructive">{error}</p>}
        </DialogContent>
      </Dialog>
    </>
  )
}
