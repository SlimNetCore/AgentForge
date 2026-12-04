import { useState } from 'react'

import { Markdown, splitFrontmatter } from '@/components/chat/Markdown'
import { cn } from '@/lib/utils'

/** Contenu texte avec bascule Aperçu (Markdown rendu) / Brut. */
export function RichText({ text, empty = '—', className, defaultMode = 'preview' }: { text: string; empty?: string; className?: string; defaultMode?: 'preview' | 'raw' }) {
  const [mode, setMode] = useState<'preview' | 'raw'>(defaultMode)
  if (!text.trim()) return <p className="rounded border border-dashed p-3 text-sm text-muted-foreground">{empty}</p>
  const { meta, body } = splitFrontmatter(text)
  return (
    <div className={cn('flex min-h-0 flex-col gap-1.5', className)}>
      <div className="flex justify-end">
        <div className="flex overflow-hidden rounded-md border text-xs">
          {(['preview', 'raw'] as const).map((m) => (
            <button key={m} type="button" onClick={() => setMode(m)} className={cn('px-2 py-0.5', mode === m ? 'bg-accent font-medium' : 'text-muted-foreground hover:bg-accent/50')}>
              {m === 'preview' ? 'Aperçu' : 'Brut'}
            </button>
          ))}
        </div>
      </div>
      <div className="max-h-[50vh] overflow-auto rounded-lg bg-muted/30 p-3">
        {mode === 'raw' ? (
          <pre className="text-xs whitespace-pre-wrap">{text}</pre>
        ) : (
          <>
            {meta.length > 0 && (
              <dl className="mb-3 grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5 rounded border bg-card/50 p-2 text-xs">
                {meta.map(([k, v]) => (
                  <div key={k} className="contents">
                    <dt className="font-medium text-muted-foreground">{k}</dt>
                    <dd className="min-w-0 truncate" title={v}>
                      {v}
                    </dd>
                  </div>
                ))}
              </dl>
            )}
            <Markdown text={body} plain />
          </>
        )}
      </div>
    </div>
  )
}
