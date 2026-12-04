import { Trash2 } from 'lucide-react'
import { useEffect, useState } from 'react'

import { ConfirmDelete } from '@/components/ConfirmDelete'
import { api } from '@/lib/api'
import type { Pipeline } from '@/lib/types'

/** Suppression d'un pipeline, avec le choix de supprimer aussi les agents qu'il est seul à utiliser. */
export function DeletePipeline({ pipeline, onDeleted }: { pipeline: Pipeline; onDeleted: () => Promise<void> }) {
  const [exclusive, setExclusive] = useState<string[]>([])
  const [withAgents, setWithAgents] = useState(false)
  useEffect(() => {
    setWithAgents(false)
    void api.pipelineExclusiveAgents(pipeline.id).then(setExclusive).catch(() => setExclusive([]))
  }, [pipeline.id])

  return (
    <ConfirmDelete
      title={`Supprimer le pipeline « ${pipeline.name} » ?`}
      description="Ses liens, son déclencheur et son jeu d’évaluation sont supprimés. La trace de ses exécutions passées est conservée. Cette action est définitive."
      onConfirm={async () => {
        await api.pipelineDeleteFull(pipeline.id, withAgents)
        await onDeleted()
      }}
      variant="ghost"
      size="sm"
      trigger={<Trash2 className="size-3.5" />}
      triggerTitle="Supprimer le pipeline"
    >
      {exclusive.length > 0 ? (
        <label className="flex items-start gap-2 rounded-md border p-2 text-sm">
          <input type="checkbox" className="mt-1" checked={withAgents} onChange={(e) => setWithAgents(e.target.checked)} />
          <span>
            Supprimer aussi les {exclusive.length} agent(s) utilisés uniquement par ce pipeline
            <span className="block text-xs text-muted-foreground">{exclusive.join(', ')}</span>
          </span>
        </label>
      ) : (
        <p className="text-xs text-muted-foreground">Ses agents servent aussi à d’autres pipelines (ou il n’en a pas) : ils sont conservés.</p>
      )}
    </ConfirmDelete>
  )
}
