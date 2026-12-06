import { Check, Eye, MessageSquarePlus, Pencil, Search, Trash2 } from 'lucide-react'
import { useState } from 'react'

import { ConfirmDelete } from '@/components/ConfirmDelete'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import type { AssistantSession, SharedSession } from '@/lib/api'

/** « il y a 5 min », « hier », sinon la date. */
export function relativeDate(iso: string, now = Date.now()): string {
  const minutes = Math.round((now - new Date(iso).getTime()) / 60_000)
  if (minutes < 1) return 'à l’instant'
  if (minutes < 60) return `il y a ${minutes} min`
  const hours = Math.round(minutes / 60)
  if (hours < 24) return `il y a ${hours} h`
  if (hours < 48) return 'hier'
  return new Date(iso).toLocaleDateString('fr-FR')
}

interface Props {
  sessions: AssistantSession[]
  activeId: string | null
  onSelect: (id: string) => void
  onNew: () => void
  onRename: (id: string, title: string) => void
  onDelete: (id: string) => void | Promise<void>
  /** Conversations que des collègues ont partagées en lecture. */
  shared?: SharedSession[]
  sharedActiveId?: string | null
  onSelectShared?: (id: string) => void
}

/** Colonne des conversations : recherche, renommage, suppression. */
export function SessionList({ sessions, activeId, onSelect, onNew, onRename, onDelete, shared = [], sharedActiveId = null, onSelectShared }: Props) {
  const [query, setQuery] = useState('')
  const [editing, setEditing] = useState<{ id: string; title: string } | null>(null)
  const shown = sessions.filter((s) => (s.title || 'Nouvelle conversation').toLowerCase().includes(query.trim().toLowerCase()))
  return (
    <aside className="flex w-60 shrink-0 flex-col border-r" data-testid="assistant-sessions">
      <div className="grid gap-2 border-b p-2">
        <Button size="sm" onClick={onNew}>
          <MessageSquarePlus className="size-3.5" /> Nouvelle conversation
        </Button>
        <div className="relative">
          <Search className="absolute left-2 top-2 size-3.5 text-muted-foreground" />
          <Input className="h-8 pl-7 text-xs" placeholder="Rechercher…" value={query} onChange={(e) => setQuery(e.target.value)} />
        </div>
      </div>
      <ul className="min-h-0 flex-1 overflow-y-auto p-1">
        {shown.length === 0 && <li className="p-2 text-xs text-muted-foreground">{sessions.length === 0 ? 'Aucune conversation pour l’instant.' : 'Aucun résultat.'}</li>}
        {shown.map((s) => (
          <li key={s.id} data-testid="assistant-session" className={`group rounded-md ${s.id === activeId ? 'bg-accent' : 'hover:bg-accent/50'}`}>
            {editing?.id === s.id ? (
              <form
                className="flex items-center gap-1 p-1"
                onSubmit={(e) => {
                  e.preventDefault()
                  if (editing.title.trim()) onRename(s.id, editing.title.trim())
                  setEditing(null)
                }}
              >
                <Input autoFocus className="h-7 text-xs" value={editing.title} onChange={(e) => setEditing({ id: s.id, title: e.target.value })} />
                <Button type="submit" size="icon" variant="ghost" className="size-7" title="Valider">
                  <Check className="size-3.5" />
                </Button>
              </form>
            ) : (
              <div className="flex items-center gap-1 pr-1">
                <button type="button" className="min-w-0 flex-1 px-2 py-1.5 text-left" onClick={() => onSelect(s.id)}>
                  <div className="truncate text-xs font-medium">{s.title || 'Nouvelle conversation'}</div>
                  <div className="text-[10px] text-muted-foreground">{s.running_task ? 'en cours…' : relativeDate(s.updated_at)}</div>
                </button>
                <Button size="icon" variant="ghost" className="size-6 opacity-0 group-hover:opacity-100" title="Renommer" onClick={() => setEditing({ id: s.id, title: s.title })}>
                  <Pencil className="size-3" />
                </Button>
                <ConfirmDelete
                  title="Supprimer cette conversation ?"
                  description="La conversation et ses messages sont supprimés. Ce que l’Assistant a créé dans le Studio reste en place."
                  onConfirm={async () => { await onDelete(s.id) }}
                  size="icon"
                  className="size-6 opacity-0 group-hover:opacity-100"
                  trigger={<Trash2 className="size-3" />}
                />
              </div>
            )}
          </li>
        ))}
      </ul>
      {shared.length > 0 && (
        <div className="border-t p-1" data-testid="assistant-shared-list">
          <div className="px-2 py-1 text-[10px] font-medium uppercase text-muted-foreground">Partagées avec moi</div>
          <ul className="max-h-40 overflow-y-auto">
            {shared.map(({ session: s, owner_name }) => (
              <li key={s.id} className={`rounded-md ${s.id === sharedActiveId ? 'bg-accent' : 'hover:bg-accent/50'}`}>
                <button type="button" className="flex w-full items-center gap-1.5 px-2 py-1.5 text-left" onClick={() => onSelectShared?.(s.id)}>
                  <Eye className="size-3 shrink-0 text-muted-foreground" />
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-xs font-medium">{s.title || 'Nouvelle conversation'}</span>
                    <span className="block text-[10px] text-muted-foreground">{owner_name} · {s.running_task ? 'en cours…' : relativeDate(s.updated_at)}</span>
                  </span>
                </button>
              </li>
            ))}
          </ul>
        </div>
      )}
    </aside>
  )
}
