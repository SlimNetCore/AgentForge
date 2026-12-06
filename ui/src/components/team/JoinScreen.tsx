import { Users } from 'lucide-react'
import { useEffect, useState, type FormEvent } from 'react'

import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { errorMessage } from '@/lib/api'
import { teamRequest } from '@/lib/transport'
import { canLeave, useSession, type TeamUser } from '@/stores/session'

interface Info {
  team: boolean
  needs_setup: boolean
}
interface Opened {
  token: string
  user: TeamUser
}

/** Porte d'entrée d'un espace d'équipe : connexion, ou création du premier compte si l'espace est neuf. */
export function JoinScreen() {
  const serverUrl = useSession((s) => s.serverUrl) ?? ''
  const signIn = useSession((s) => s.signIn)
  const leave = useSession((s) => s.leave)
  const [info, setInfo] = useState<Info | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [form, setForm] = useState({ token: '', name: '', email: '', password: '' })
  const set = (k: keyof typeof form) => (e: { target: { value: string } }) => setForm((f) => ({ ...f, [k]: e.target.value }))

  useEffect(() => {
    let alive = true
    teamRequest<Info>(serverUrl, '/api/team/info')
      .then((i) => alive && setInfo(i))
      .catch((e) => alive && setError(errorMessage(e)))
    return () => {
      alive = false
    }
  }, [serverUrl])

  const setup = info?.needs_setup === true
  const submit = async (e: FormEvent) => {
    e.preventDefault()
    setBusy(true)
    setError(null)
    try {
      const body = setup ? form : { email: form.email, password: form.password }
      const opened = await teamRequest<Opened>(serverUrl, setup ? '/api/team/setup' : '/api/team/login', body)
      signIn(serverUrl, opened.token, opened.user)
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <div data-testid="team-join" className="flex min-h-screen items-center justify-center bg-background p-5 text-foreground">
      <Card className="w-full max-w-sm">
        <CardHeader>
          <CardTitle className="flex items-center gap-2">
            <Users className="size-4" /> {setup ? 'Créer l’espace d’équipe' : 'Espace d’équipe AgentForge'}
          </CardTitle>
          <CardDescription>
            {setup ? 'Cet espace est neuf : créez le compte administrateur. Le jeton d’installation est celui défini au démarrage du serveur.' : 'Connectez-vous avec le compte que votre administrateur vous a créé.'}
            <span className="mt-1 block truncate font-mono text-[11px]">{serverUrl}</span>
          </CardDescription>
        </CardHeader>
        <CardContent>
          <form onSubmit={(e) => void submit(e)} className="grid gap-3">
            {setup && (
              <>
                <div className="grid gap-1.5">
                  <Label htmlFor="join-token">Jeton d’installation</Label>
                  <Input id="join-token" type="password" autoComplete="off" required value={form.token} onChange={set('token')} />
                </div>
                <div className="grid gap-1.5">
                  <Label htmlFor="join-name">Votre nom</Label>
                  <Input id="join-name" autoComplete="name" required value={form.name} onChange={set('name')} />
                </div>
              </>
            )}
            <div className="grid gap-1.5">
              <Label htmlFor="join-email">Adresse e-mail</Label>
              <Input id="join-email" type="email" autoComplete="username" required value={form.email} onChange={set('email')} />
            </div>
            <div className="grid gap-1.5">
              <Label htmlFor="join-password">Mot de passe{setup ? ' (10 caractères au moins)' : ''}</Label>
              <Input id="join-password" type="password" autoComplete={setup ? 'new-password' : 'current-password'} required minLength={setup ? 10 : undefined} value={form.password} onChange={set('password')} />
            </div>
            {error && (
              <p data-testid="team-join-error" role="alert" className="text-sm text-destructive">
                {error}
              </p>
            )}
            <Button type="submit" disabled={busy || !info}>
              {busy ? 'Un instant…' : setup ? 'Créer le compte administrateur' : 'Se connecter'}
            </Button>
            {canLeave() && (
              <Button type="button" variant="ghost" onClick={leave}>
                Revenir au mode local
              </Button>
            )}
          </form>
        </CardContent>
      </Card>
    </div>
  )
}
