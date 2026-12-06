import { Lock } from 'lucide-react'
import { useEffect, useState } from 'react'

import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { api, errorMessage, type AccessSubject, type TeamGroup, type TeamMember } from '@/lib/api'
import type { Pipeline } from '@/lib/types'

const same = (a: AccessSubject, b: AccessSubject) => a.type === b.type && a.id === b.id

/** Réserver un pipeline à certains membres ou groupes (administrateurs, espace d'équipe). */
export function AccessDialog({ pipeline }: { pipeline: Pipeline }) {
  const [open, setOpen] = useState(false)
  const [subjects, setSubjects] = useState<AccessSubject[]>([])
  const [members, setMembers] = useState<TeamMember[]>([])
  const [groups, setGroups] = useState<TeamGroup[]>([])
  const [error, setError] = useState<string | null>(null)
  const [saved, setSaved] = useState(false)

  useEffect(() => {
    setSubjects([])
    void api.pipelineAccessGet(pipeline.id).then(setSubjects).catch(() => undefined)
  }, [pipeline.id])
  useEffect(() => {
    if (!open) return
    setSaved(false)
    setError(null)
    void Promise.all([api.pipelineAccessGet(pipeline.id), api.userList(), api.groupList()])
      .then(([s, m, g]) => {
        setSubjects(s)
        setMembers(m)
        setGroups(g)
      })
      .catch((e) => setError(errorMessage(e)))
  }, [open, pipeline.id])

  const toggle = (s: AccessSubject) => {
    setSaved(false)
    setSubjects((cur) => (cur.some((x) => same(x, s)) ? cur.filter((x) => !same(x, s)) : [...cur, s]))
  }
  const save = async (next: AccessSubject[]) => {
    setError(null)
    try {
      await api.pipelineAccessSet(pipeline.id, next)
      setSubjects(next)
      setSaved(true)
    } catch (e) {
      setError(errorMessage(e))
    }
  }
  const restricted = subjects.length > 0

  return (
    <>
      <Button type="button" variant="outline" size="sm" onClick={() => setOpen(true)} title="Qui peut voir ce pipeline" data-testid="access-open">
        <Lock className="size-3.5" /> {restricted ? 'Accès restreint' : 'Accès'}
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="flex max-h-[90vh] w-[95vw] flex-col gap-3 overflow-y-auto sm:max-w-lg">
          <DialogHeader>
            <DialogTitle>Accès — {pipeline.name}</DialogTitle>
            <DialogDescription>
              {restricted
                ? 'Seuls les membres et groupes cochés voient ce pipeline, ses exécutions et leur activité. Les administrateurs voient toujours tout ; pour les autres, il est introuvable.'
                : 'Ce pipeline est visible de tous les membres. Cochez des membres ou des groupes pour le réserver.'}
            </DialogDescription>
          </DialogHeader>
          {groups.length > 0 && (
            <fieldset className="grid gap-1">
              <legend className="text-xs font-medium text-muted-foreground">Groupes</legend>
              {groups.map((g) => (
                <label key={g.id} className="flex items-center gap-2 text-sm">
                  <input type="checkbox" checked={subjects.some((s) => same(s, { type: 'group', id: g.id }))} onChange={() => toggle({ type: 'group', id: g.id })} /> {g.name} <span className="text-xs text-muted-foreground">({g.members.length})</span>
                </label>
              ))}
            </fieldset>
          )}
          <fieldset className="grid gap-1">
            <legend className="text-xs font-medium text-muted-foreground">Membres</legend>
            {members.map((m) => (
              <label key={m.id} className="flex items-center gap-2 text-sm">
                <input type="checkbox" checked={subjects.some((s) => same(s, { type: 'user', id: m.id }))} onChange={() => toggle({ type: 'user', id: m.id })} /> {m.name} <span className="text-xs text-muted-foreground">{m.email}</span>
              </label>
            ))}
          </fieldset>
          {error && <p role="alert" className="text-sm text-destructive">{error}</p>}
          {saved && <p role="status" className="text-sm text-muted-foreground">Enregistré.</p>}
          <div className="flex justify-between gap-2">
            <Button type="button" variant="ghost" disabled={!restricted} onClick={() => void save([])}>
              Ouvrir à tous
            </Button>
            <Button type="button" onClick={() => void save(subjects)}>
              Enregistrer
            </Button>
          </div>
        </DialogContent>
      </Dialog>
    </>
  )
}
