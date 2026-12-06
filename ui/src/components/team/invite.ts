// Liens d'invitation : fabrication, lecture, état affiché. Le jeton vit dans la partie « # » du lien (le navigateur
// ne l'envoie pas avec la page) ; pour le vérifier, l'application le poste dans le corps d'une requête, jamais dans l'adresse.

export const INVITE_KEY = 'agentforge.invite'

const same = (a: string, b: string) => a.replace(/\/+$/, '') === b.replace(/\/+$/, '')

/** Garde un lien collé, avec l'adresse d'où il vient : il ne servira à aucun autre espace. */
export function storeInvite(address: string, token: string): void {
  sessionStorage.setItem(INVITE_KEY, JSON.stringify({ address, token }))
}

/** Le jeton gardé pour cet espace, ou `null` (un jeton d'un autre espace est oublié). */
export function storedInviteFor(address: string): string | null {
  try {
    const v = JSON.parse(sessionStorage.getItem(INVITE_KEY) ?? 'null') as { address?: string; token?: string } | null
    if (v?.address && v.token && same(v.address, address) && TOKEN.test(v.token)) return v.token
  } catch {
    // valeur illisible : oubliée ci-dessous
  }
  sessionStorage.removeItem(INVITE_KEY)
  return null
}

export function forgetStoredInvite(): void {
  sessionStorage.removeItem(INVITE_KEY)
}

export interface InvitationInfo {
  id: string
  role: string
  created_at: string
  expires_at: string
  used_at: string | null
  revoked_at: string | null
}

export const VALIDITIES = [
  { hours: 24, label: '1 jour' },
  { hours: 168, label: '7 jours' },
  { hours: 720, label: '30 jours' },
]

const TOKEN = /^[0-9a-f]{32,128}$/i

export function inviteLink(serverUrl: string, token: string): string {
  return `${serverUrl.replace(/\/+$/, '')}/#/join?token=${token}`
}

/** Le jeton d'un fragment d'adresse (`#/join?token=…`), ou `null`. */
export function tokenFromHash(hash: string): string | null {
  const m = /^#\/join\?token=([^&\s]+)$/.exec(hash.trim())
  return m && TOKEN.test(m[1]) ? m[1] : null
}

/** Un lien collé tel quel : l'adresse de l'espace et le jeton, ou `null` si ce n'en est pas un. */
export function parseInvite(text: string): { address: string; token: string } | null {
  const i = text.trim().indexOf('#')
  if (i < 0) return null
  const token = tokenFromHash(text.trim().slice(i))
  const address = text.trim().slice(0, i).replace(/\/+$/, '')
  return token && /^https?:\/\/\S+$/.test(address) ? { address, token } : null
}

export type InviteState = 'valide' | 'utilisée' | 'révoquée' | 'expirée'

export function inviteState(i: InvitationInfo, now: number): InviteState {
  if (i.used_at) return 'utilisée'
  if (i.revoked_at) return 'révoquée'
  return new Date(i.expires_at).getTime() <= now ? 'expirée' : 'valide'
}
