import { useCallback, useEffect, useState, type FormEvent } from 'react'

import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { api, errorMessage, type TeamGroup, type TeamMember } from '@/lib/api'

/** Groupes de membres (administrateurs) : ils servent à réserver un pipeline à une équipe. */
export function GroupsPanel() {
  const [groups, setGroups] = useState<TeamGroup[]>([])
  const [members, setMembers] = useState<TeamMember[]>([])
  const [name, setName] = useState('')
  const [error, setError] = useState<string | null>(null)
  const load = useCallback(() => {
    void Promise.all([api.groupList(), api.userList()]).then(([g, m]) => {
      setGroups(g)
      setMembers(m)
    }).catch((e) => setError(errorMessage(e)))
  }, [])
  useEffect(load, [load])

  const run = async (action: () => Promise<unknown>) => {
    setError(null)
    try {
      await action()
      load()
    } catch (e) {
      setError(errorMessage(e))
    }
  }
  const create = (e: FormEvent) => {
    e.preventDefault()
    void run(async () => {
      await api.groupCreate(name)
      setName('')
    })
  }
  const toggle = (g: TeamGroup, id: string) => void run(() => api.groupSetMembers(g.id, g.members.includes(id) ? g.members.filter((m) => m !== id) : [...g.members, id]))

  return (
    <div data-testid="team-groups" className="grid gap-3">
      <Label>Groupes</Label>
      <ul className="grid gap-1.5">
        {groups.map((g) => (
          <li key={g.id} data-testid="group" className="grid gap-1.5 rounded-lg border px-2.5 py-1.5 text-sm">
            <div className="flex items-center gap-2">
              <span className="min-w-0 flex-1 truncate font-medium">{g.name}</span>
              <span className="text-xs text-muted-foreground">{g.members.length} membre(s)</span>
              <Button size="sm" variant="ghost" onClick={() => window.confirm(`Supprimer le groupe « ${g.name} » ? Si ses membres ont accès à des pipelines réservés, ils le perdent ; la suppression est refusée si ce groupe est le seul accès d'un pipeline.`) && void run(() => api.groupDelete(g.id))}>
                Supprimer
              </Button>
            </div>
            <div className="flex flex-wrap gap-x-4 gap-y-1">
              {members.map((m) => (
                <label key={m.id} className="flex items-center gap-1.5 text-xs">
                  <input type="checkbox" checked={g.members.includes(m.id)} onChange={() => toggle(g, m.id)} /> {m.name}
                </label>
              ))}
            </div>
          </li>
        ))}
      </ul>
      <form onSubmit={create} className="flex flex-wrap gap-2 rounded-lg border border-dashed p-2.5">
        <Input className="w-56" placeholder="Nom du groupe" required maxLength={60} value={name} onChange={(e) => setName(e.target.value)} />
        <Button type="submit">Créer le groupe</Button>
      </form>
      {error && <p role="alert" className="text-sm text-destructive">{error}</p>}
    </div>
  )
}
