import { Check, Copy } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'

import { SimpleSelect } from '@/components/SimpleSelect'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Label } from '@/components/ui/label'
import { api, errorMessage } from '@/lib/api'
import { timeAgo } from '@/lib/ui'
import { ROLE_LABELS, useSession, type TeamRole } from '@/stores/session'

import { inviteLink, inviteState, VALIDITIES, type InvitationInfo } from './invite'

// Un lien ne donne jamais le rôle d'administrateur : on le nomme depuis la liste des membres.
const ROLES = (['editor', 'operator', 'viewer'] as TeamRole[]).map((value) => ({ value, label: ROLE_LABELS[value] }))

/** Invitations par lien (administrateurs) : le lien n'est montré qu'une fois, à sa création. */
export function InvitePanel() {
  const serverUrl = useSession((s) => s.serverUrl) ?? ''
  const [list, setList] = useState<InvitationInfo[]>([])
  const [role, setRole] = useState<TeamRole>('editor')
  const [hours, setHours] = useState('168')
  const [fresh, setFresh] = useState<{ link: string; role: string } | null>(null)
  const [copied, setCopied] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const load = useCallback(() => void api.invitationList().then(setList).catch((e) => setError(errorMessage(e))), [])
  useEffect(load, [load])

  const [busy, setBusy] = useState(false)
  const create = async () => {
    if (busy) return
    setBusy(true)
    setError(null)
    setCopied(false)
    try {
      const made = await api.invitationCreate(role, Number(hours))
      setFresh({ link: inviteLink(serverUrl, made.token), role: made.role })
      load()
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setBusy(false)
    }
  }
  const revoke = (id: string) =>
    void api
      .invitationRevoke(id)
      .then(load)
      .catch((e) => setError(errorMessage(e)))
  const copy = async () => {
    if (!fresh) return
    try {
      await navigator.clipboard.writeText(fresh.link)
      setCopied(true)
    } catch {
      setError('Copie impossible : sélectionnez le lien (cliquez dans le champ) et copiez-le à la main.')
    }
  }
  const now = Date.now()

  return (
    <div data-testid="team-invitations" className="grid gap-3">
      <Label>Invitations par lien</Label>
      <div className="flex flex-wrap items-center gap-2 rounded-lg border border-dashed p-2.5">
        <span className="basis-full text-xs text-muted-foreground">La personne ouvre le lien, choisit son nom et son mot de passe : vous n’avez rien à lui transmettre d’autre. Un lien ne sert qu’une fois.</span>
        <div className="w-40">
          <SimpleSelect value={role} options={ROLES} onChange={setRole} />
        </div>
        <div className="w-36">
          <SimpleSelect value={hours} options={VALIDITIES.map((v) => ({ value: String(v.hours), label: `Valable ${v.label}` }))} onChange={setHours} />
        </div>
        <Button type="button" disabled={busy} onClick={() => void create()}>
          Créer un lien
        </Button>
      </div>
      {fresh && (
        <div data-testid="invitation-link" className="grid gap-1.5 rounded-lg border bg-muted/40 p-2.5">
          <span className="text-xs text-muted-foreground">Lien pour un membre « {ROLE_LABELS[fresh.role as TeamRole] ?? fresh.role} ». Copiez-le maintenant : il ne sera plus affiché.</span>
          <div className="flex gap-2">
            <input readOnly aria-label="Lien d’invitation" className="min-w-0 flex-1 rounded-md border bg-background px-2 py-1 font-mono text-xs" value={fresh.link} onFocus={(e) => e.currentTarget.select()} />
            <Button type="button" size="sm" variant="outline" onClick={() => void copy()}>
              {copied ? <Check className="size-3.5" /> : <Copy className="size-3.5" />} {copied ? 'Copié' : 'Copier'}
            </Button>
          </div>
        </div>
      )}
      <ul className="grid gap-1.5">
        {list.map((i) => {
          const state = inviteState(i, now)
          return (
            <li key={i.id} data-testid="invitation" className="flex flex-wrap items-center gap-2 rounded-lg border px-2.5 py-1.5 text-sm">
              <span className="min-w-0 flex-1">
                {ROLE_LABELS[i.role as TeamRole] ?? i.role}
                <span className="ml-2 text-xs text-muted-foreground">créée {timeAgo(i.created_at)}</span>
              </span>
              <Badge variant={state === 'valide' ? 'default' : 'outline'}>{state}</Badge>
              {state === 'valide' && (
                <Button size="sm" variant="ghost" onClick={() => revoke(i.id)}>
                  Révoquer
                </Button>
              )}
            </li>
          )
        })}
      </ul>
      {error && <p role="alert" className="text-sm text-destructive">{error}</p>}
    </div>
  )
}
