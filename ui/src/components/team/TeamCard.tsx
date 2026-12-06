import { useCallback, useEffect, useState, type FormEvent } from 'react'

import { SimpleSelect } from '@/components/SimpleSelect'
import { GroupsPanel } from './GroupsPanel'
import { INVITE_KEY, parseInvite } from './invite'
import { PublishDialog } from './PublishDialog'
import { InvitePanel } from './InvitePanel'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { api, errorMessage, type TeamMember } from '@/lib/api'
import { teamRequest } from '@/lib/transport'
import { canLeave, ROLE_LABELS, useCan, useSession, type TeamRole } from '@/stores/session'

const ROLES = (Object.keys(ROLE_LABELS) as TeamRole[]).map((value) => ({ value, label: ROLE_LABELS[value] }))

/** Réglages « Espace d'équipe » : rejoindre un espace (mode local), ou son compte et les membres (en équipe). */
export function TeamCard() {
  const serverUrl = useSession((s) => s.serverUrl)
  return serverUrl ? <TeamSpace serverUrl={serverUrl} /> : <JoinCard />
}

function JoinCard() {
  const join = useSession((s) => s.join)
  const [url, setUrl] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const submit = async (e: FormEvent) => {
    e.preventDefault()
    setBusy(true)
    setError(null)
    // Un lien d'invitation collé tel quel : l'adresse sert à rejoindre, le jeton attend l'écran d'arrivée.
    const pasted = parseInvite(url)
    const address = pasted ? pasted.address : /^https?:\/\//.test(url.trim()) ? url.trim() : `https://${url.trim()}`
    try {
      const info = await teamRequest<{ team?: boolean }>(address, '/api/team/info')
      if (!info?.team) throw 'Cette adresse ne répond pas comme un espace d’équipe AgentForge.'
      if (pasted) sessionStorage.setItem(INVITE_KEY, pasted.token)
      join(address)
    } catch (err) {
      setError(errorMessage(err))
      setBusy(false)
    }
  }
  return (
    <Card data-testid="team-card">
      <CardHeader>
        <CardTitle>Espace d’équipe</CardTitle>
        <CardDescription>
          Travaillez à plusieurs sur les mêmes agents et pipelines, hébergés sur un serveur d’équipe. Vos données locales restent sur cette machine : elles ne sont ni envoyées ni modifiées, et vous y revenez quand vous voulez.
        </CardDescription>
      </CardHeader>
      <CardContent>
        <form onSubmit={(e) => void submit(e)} className="grid gap-2">
          <Label htmlFor="team-url">Adresse de l’espace ou lien d’invitation</Label>
          <div className="flex gap-2">
            <Input id="team-url" placeholder="https://agentforge.monequipe.fr" required value={url} onChange={(e) => setUrl(e.target.value)} />
            <Button type="submit" disabled={busy}>
              Rejoindre
            </Button>
          </div>
          {error && <p role="alert" className="text-sm text-destructive">{error}</p>}
        </form>
        <div className="mt-3">
          <PublishDialog />
        </div>
      </CardContent>
    </Card>
  )
}

function TeamSpace({ serverUrl }: { serverUrl: string }) {
  const user = useSession((s) => s.user)
  const leave = useSession((s) => s.leave)
  const admin = useCan('admin')
  return (
    <Card data-testid="team-card">
      <CardHeader>
        <CardTitle>Espace d’équipe</CardTitle>
        <CardDescription>
          Connecté à <span className="font-mono">{serverUrl}</span> en tant que {user?.name} ({user ? ROLE_LABELS[user.role] : ''}).
        </CardDescription>
      </CardHeader>
      <CardContent className="grid gap-5">
        <PasswordForm />
        {admin && <MembersPanel selfId={user?.id ?? null} />}
        {admin && <InvitePanel />}
        {admin && <GroupsPanel />}
        {canLeave() && (
          <div>
            <Button variant="outline" onClick={leave}>
              Revenir au mode local
            </Button>
          </div>
        )}
      </CardContent>
    </Card>
  )
}

function PasswordForm() {
  const [current, setCurrent] = useState('')
  const [next, setNext] = useState('')
  const [msg, setMsg] = useState<{ ok: boolean; text: string } | null>(null)
  const submit = async (e: FormEvent) => {
    e.preventDefault()
    setMsg(null)
    try {
      await api.meChangePassword(current, next)
      setCurrent('')
      setNext('')
      setMsg({ ok: true, text: 'Mot de passe changé. Vos autres appareils devront se reconnecter.' })
    } catch (err) {
      setMsg({ ok: false, text: errorMessage(err) })
    }
  }
  return (
    <form onSubmit={(e) => void submit(e)} className="grid gap-2">
      <Label>Changer mon mot de passe</Label>
      <div className="flex flex-wrap gap-2">
        <Input className="w-48" type="password" autoComplete="current-password" placeholder="Actuel" required value={current} onChange={(e) => setCurrent(e.target.value)} />
        <Input className="w-48" type="password" autoComplete="new-password" placeholder="Nouveau (10 caractères au moins)" required minLength={10} value={next} onChange={(e) => setNext(e.target.value)} />
        <Button type="submit" variant="outline">
          Changer
        </Button>
      </div>
      {msg && <p role={msg.ok ? 'status' : 'alert'} className={msg.ok ? 'text-sm text-muted-foreground' : 'text-sm text-destructive'}>{msg.text}</p>}
    </form>
  )
}

/** Gestion des membres, réservée aux administrateurs. */
export function MembersPanel({ selfId }: { selfId: string | null }) {
  const [members, setMembers] = useState<TeamMember[]>([])
  const [error, setError] = useState<string | null>(null)
  const [draft, setDraft] = useState({ name: '', email: '', password: '', role: 'editor' as TeamRole })
  const load = useCallback(() => void api.userList().then(setMembers).catch((e) => setError(errorMessage(e))), [])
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
      await api.userCreate(draft.email, draft.name, draft.role, draft.password)
      setDraft({ name: '', email: '', password: '', role: 'editor' })
    })
  }
  const reset = (m: TeamMember) => {
    const password = window.prompt(`Nouveau mot de passe pour ${m.name} (10 caractères au moins). Ses sessions ouvertes seront fermées.`)
    if (password) void run(() => api.userResetPassword(m.id, password))
  }

  return (
    <div data-testid="team-members" className="grid gap-3">
      <Label>Membres</Label>
      <ul className="grid gap-1.5">
        {members.map((m) => (
          <li key={m.id} data-testid="team-member" className="flex flex-wrap items-center gap-2 rounded-lg border px-2.5 py-1.5 text-sm">
            <span className="min-w-0 flex-1">
              <span className="block truncate font-medium">
                {m.name} {m.id === selfId && <span className="text-muted-foreground">(vous)</span>}
              </span>
              <span className="block truncate text-xs text-muted-foreground">{m.email}</span>
            </span>
            {m.disabled && <Badge variant="outline">Désactivé</Badge>}
            <div className="w-40">
              <SimpleSelect value={m.role as TeamRole} options={ROLES} onChange={(role) => void run(() => api.userUpdate(m.id, m.name, role, m.disabled))} />
            </div>
            <Button size="sm" variant="ghost" onClick={() => reset(m)}>
              Mot de passe
            </Button>
            <Button size="sm" variant="ghost" disabled={m.id === selfId} onClick={() => void run(() => api.userUpdate(m.id, m.name, m.role, !m.disabled))}>
              {m.disabled ? 'Réactiver' : 'Désactiver'}
            </Button>
          </li>
        ))}
      </ul>
      <form onSubmit={create} className="grid gap-2 rounded-lg border border-dashed p-2.5">
        <span className="text-xs text-muted-foreground">Ajouter un membre : transmettez-lui l’adresse de l’espace, son e-mail et ce mot de passe provisoire, qu’il changera ici.</span>
        <div className="flex flex-wrap gap-2">
          <Input className="w-40" placeholder="Nom" required value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
          <Input className="w-52" type="email" placeholder="E-mail" required value={draft.email} onChange={(e) => setDraft({ ...draft, email: e.target.value })} />
          <Input className="w-52" type="password" autoComplete="new-password" placeholder="Mot de passe provisoire" required minLength={10} value={draft.password} onChange={(e) => setDraft({ ...draft, password: e.target.value })} />
          <div className="w-40">
            <SimpleSelect value={draft.role} options={ROLES} onChange={(role) => setDraft({ ...draft, role })} />
          </div>
          <Button type="submit">Ajouter</Button>
        </div>
      </form>
      {error && <p role="alert" className="text-sm text-destructive">{error}</p>}
    </div>
  )
}
