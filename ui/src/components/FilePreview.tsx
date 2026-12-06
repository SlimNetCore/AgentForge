import { Download, FileText, ImageIcon } from 'lucide-react'
import { useEffect, useState } from 'react'

import { api, errorMessage } from '@/lib/api'
import type { AgentStep } from '@/lib/types'

export interface ProducedFile {
  path: string
  kind: 'image' | 'pdf'
  /** Outil à l'origine du fichier. */
  tool: string
}

// Sorties des outils de création : « image générée : x.png (…) », « illustration créée : x.png (…) », « PDF créé : x.pdf (…) ».
const PRODUCED = /^(image générée|illustration créée|PDF créé) : (.+?) \(/

/** Fichier créé par l'observation d'un outil (null si ce n'est pas une création de fichier). */
export function producedFile(step: Pick<AgentStep, 'kind' | 'name' | 'content' | 'is_error'>): ProducedFile | null {
  if (step.kind !== 'observation' || step.is_error) return null
  const m = PRODUCED.exec(step.content.trim())
  if (!m) return null
  return { path: m[2], kind: m[1] === 'PDF créé' ? 'pdf' : 'image', tool: step.name ?? '' }
}

/** Fichiers produits (dédoublonnés, le plus récent d'un même chemin l'emporte). */
export function producedFiles(steps: AgentStep[]): ProducedFile[] {
  const byPath = new Map<string, ProducedFile>()
  for (const s of steps) {
    const f = producedFile(s)
    if (f) byPath.set(f.path, f)
  }
  return [...byPath.values()]
}

const toBlobUrl = (mime: string, b64: string) => {
  const bin = atob(b64)
  const bytes = new Uint8Array(bin.length)
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i)
  return URL.createObjectURL(new Blob([bytes], { type: mime }))
}

/** Aperçu d'un fichier du dossier de travail des agents : image affichée, PDF dans un lecteur intégré. */
export function FilePreview({ path, taskId, compact = false }: { path: string; taskId?: string; compact?: boolean }) {
  const [state, setState] = useState<{ url: string; mime: string; size: number } | null>(null)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    let url: string | null = null
    let cancelled = false
    setState(null)
    setError(null)
    api
      .workspaceFile(path, taskId)
      .then((f) => {
        if (cancelled) return
        url = toBlobUrl(f.mime, f.data)
        setState({ url, mime: f.mime, size: f.size })
      })
      .catch((e) => !cancelled && setError(errorMessage(e)))
    return () => {
      cancelled = true
      if (url) URL.revokeObjectURL(url)
    }
  }, [path, taskId])

  const name = path.split('/').pop() ?? path
  const isPdf = state?.mime === 'application/pdf' || path.toLowerCase().endsWith('.pdf')

  return (
    <div className="overflow-hidden rounded-lg border bg-card/40">
      <div className="flex items-center gap-2 border-b px-2 py-1 text-xs">
        {isPdf ? <FileText className="size-3.5 text-state-error" /> : <ImageIcon className="size-3.5 text-sky-300" />}
        <code className="min-w-0 flex-1 truncate" title={path}>
          {path}
        </code>
        {state && <span className="text-muted-foreground">{state.size >= 1_048_576 ? `${(state.size / 1_048_576).toFixed(1)} Mo` : `${Math.max(1, Math.round(state.size / 1024))} Ko`}</span>}
        {state && (
          <a href={state.url} download={name} className="inline-flex items-center gap-1 text-primary hover:underline">
            <Download className="size-3" /> Télécharger
          </a>
        )}
      </div>
      {error && <p className="p-3 text-xs text-destructive">Aperçu indisponible : {error}</p>}
      {!state && !error && <p className="p-3 text-xs text-muted-foreground">Chargement…</p>}
      {state &&
        (isPdf ? (
          <iframe title={name} src={state.url} className={compact ? 'h-[50vh] w-full bg-white' : 'h-[68vh] w-full bg-white'} />
        ) : (
          <div className="flex justify-center bg-[repeating-conic-gradient(#8881_0%_25%,transparent_0%_50%)] bg-[length:16px_16px] p-2">
            <img src={state.url} alt={name} className={compact ? 'max-h-72 object-contain' : 'max-h-[60vh] object-contain'} />
          </div>
        ))}
    </div>
  )
}
