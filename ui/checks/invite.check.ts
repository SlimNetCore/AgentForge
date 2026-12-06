// Vérification des liens d'invitation :
//   node --experimental-strip-types ui/checks/invite.check.ts
import assert from 'node:assert/strict'

import { inviteLink, inviteState, parseInvite, tokenFromHash } from '../src/components/team/invite.ts'

const token = 'a'.repeat(64)
assert.equal(inviteLink('https://equipe.fr/', token), `https://equipe.fr/#/join?token=${token}`)
assert.equal(tokenFromHash(`#/join?token=${token}`), token)
assert.equal(tokenFromHash('#/join?token=court'), null, 'jeton trop court')
assert.equal(tokenFromHash('#/autre?token=' + token), null)
assert.equal(tokenFromHash(''), null)
assert.deepEqual(parseInvite(`  https://equipe.fr/#/join?token=${token}  `), { address: 'https://equipe.fr', token })
assert.deepEqual(parseInvite(`http://localhost:8787/#/join?token=${token}`), { address: 'http://localhost:8787', token })
assert.equal(parseInvite('https://equipe.fr'), null, 'une adresse sans jeton')
assert.equal(parseInvite(`equipe.fr/#/join?token=${token}`), null, 'sans protocole : pas un lien complet')
assert.equal(parseInvite('n’importe quoi'), null)

const base = { id: 'i', role: 'editor', created_at: '2026-01-01T00:00:00Z', used_at: null, revoked_at: null }
const now = Date.parse('2026-06-01T00:00:00Z')
assert.equal(inviteState({ ...base, expires_at: '2026-07-01T00:00:00Z' }, now), 'valide')
assert.equal(inviteState({ ...base, expires_at: '2026-05-01T00:00:00Z' }, now), 'expirée')
assert.equal(inviteState({ ...base, expires_at: '2026-07-01T00:00:00Z', revoked_at: '2026-05-01T00:00:00Z' }, now), 'révoquée')
assert.equal(inviteState({ ...base, expires_at: '2026-07-01T00:00:00Z', used_at: '2026-05-01T00:00:00Z' }, now), 'utilisée')
console.log('invite.check ok')
