import { FolderOpen } from 'lucide-react'

import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'

const inTauri = () => typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window

/** Champ de chemin de dossier avec le sélecteur natif du système (« Parcourir »). */
export function FolderInput({ id, value, onChange, placeholder }: { id?: string; value: string; onChange: (v: string) => void; placeholder?: string }) {
  const browse = async () => {
    const { open } = await import('@tauri-apps/plugin-dialog')
    const picked = await open({ directory: true, multiple: false, defaultPath: value.trim() || undefined })
    if (typeof picked === 'string') onChange(picked)
  }
  return (
    <div className="flex min-w-0 flex-1 gap-2">
      <Input id={id} value={value} placeholder={placeholder} onChange={(e) => onChange(e.target.value)} />
      {inTauri() && (
        <Button type="button" variant="outline" onClick={() => void browse()}>
          <FolderOpen className="size-4" /> Parcourir
        </Button>
      )}
    </div>
  )
}
