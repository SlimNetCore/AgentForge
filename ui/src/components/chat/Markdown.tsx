import ReactMarkdown, { type Components } from 'react-markdown'
import remarkGfm from 'remark-gfm'

import { cn } from '@/lib/utils'

/** Transforme les références `[n]` en liens internes `#cite-n` (sauf `[n](…)`). */
const linkCitations = (text: string) => text.replace(/\[(\d+)\](?!\()/g, '[[$1]](#cite-$1)')

/** Sépare le frontmatter YAML (`---`) du corps Markdown. */
export function splitFrontmatter(text: string): { meta: [string, string][]; body: string } {
  const m = /^\s*---\r?\n([\s\S]*?)\r?\n---\r?\n?([\s\S]*)$/.exec(text)
  if (!m) return { meta: [], body: text }
  const meta: [string, string][] = []
  let key = ''
  for (const line of m[1].split(/\r?\n/)) {
    const kv = /^([A-Za-z_-]+):\s*(.*)$/.exec(line)
    if (kv) {
      key = kv[1]
      meta.push([key, kv[2]])
    } else if (key && line.trim()) {
      const last = meta[meta.length - 1]
      last[1] = [last[1], line.trim().replace(/^- /, '')].filter(Boolean).join(', ')
    }
  }
  return { meta, body: m[2] }
}

interface Props {
  text: string
  onCite?: (n: number) => void
  /** Texte d'aperçu au survol d'une citation `[n]`. */
  preview?: (n: number) => string | undefined
  /** Désactive la conversion des `[n]` en badges de citation (hors chat). */
  plain?: boolean
  className?: string
}

export function Markdown({ text, onCite, preview, plain, className }: Props) {
  const components: Components = {
    a: ({ href, children, ...rest }) => {
      if (href?.startsWith('#cite-')) {
        const n = Number(href.slice(6))
        return (
          <button
            type="button"
            onClick={() => onCite?.(n)}
            title={preview?.(n)}
            className="mx-0.5 inline-flex h-4 min-w-4 items-center justify-center rounded bg-primary/20 px-1 align-text-top text-[10px] font-semibold text-primary hover:bg-primary/40"
          >
            {n}
          </button>
        )
      }
      return (
        <a href={href} target="_blank" rel="noreferrer" className="text-primary underline" {...rest}>
          {children}
        </a>
      )
    },
    p: (p) => <p className="my-2 leading-relaxed" {...p} />,
    ul: (p) => <ul className="my-2 list-disc pl-5" {...p} />,
    ol: (p) => <ol className="my-2 list-decimal pl-5" {...p} />,
    h1: (p) => <h1 className="mt-4 mb-2 text-lg font-semibold" {...p} />,
    h2: (p) => <h2 className="mt-4 mb-2 text-base font-semibold" {...p} />,
    h3: (p) => <h3 className="mt-3 mb-1 text-sm font-semibold" {...p} />,
    pre: (p) => <pre className="my-2 overflow-x-auto rounded-lg bg-black/40 p-3 text-xs" {...p} />,
    code: ({ className, ...p }) => (
      <code className={cn('rounded bg-muted px-1 py-0.5 font-mono text-[0.85em] [pre_&]:bg-transparent [pre_&]:p-0', className)} {...p} />
    ),
    table: (p) => (
      <div className="my-2 overflow-x-auto">
        <table className="text-sm" {...p} />
      </div>
    ),
    th: (p) => <th className="border px-2 py-1 text-left font-medium" {...p} />,
    td: (p) => <td className="border px-2 py-1" {...p} />,
    blockquote: (p) => <blockquote className="my-2 border-l-2 pl-3 text-muted-foreground" {...p} />,
  }
  return (
    <div className={cn('text-sm', className)}>
      <ReactMarkdown remarkPlugins={[remarkGfm]} components={components}>
        {plain ? text : linkCitations(text)}
      </ReactMarkdown>
    </div>
  )
}
