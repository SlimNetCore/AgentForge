import { Eye } from 'lucide-react'

import { Button } from '@/components/ui/button'

/** Bandeau d'une conversation d'un collègue ouverte en lecture seule. */
export function KbSharedReader({ ownerName, busy, onFork, onClose }: { ownerName: string; busy: boolean; onFork: () => void; onClose: () => void }) {
  return (
    <div className="flex flex-wrap items-center gap-2 border-b bg-muted/50 px-4 py-2 text-xs">
      <Eye className="size-3.5 text-muted-foreground" />
      <span>
        Lecture seule · de <b>{ownerName}</b>
      </span>
      <Button type="button" size="sm" className="ml-auto" disabled={busy} onClick={onFork}>
        Reprendre à mon compte
      </Button>
      <Button type="button" size="sm" variant="outline" onClick={onClose}>
        Fermer
      </Button>
    </div>
  )
}
