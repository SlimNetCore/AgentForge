// Vérification de la logique des demandes d'accord et du retour en arrière :
//   node --experimental-strip-types ui/checks/approvals.check.ts
import assert from 'node:assert/strict'

import { answerFor, approvalsFor, undoSummary } from '../src/components/assistant/approvals.ts'

const req = (id: string, task_id: string, kind: string) => ({ id, task_id, agent_id: 'platform-assistant', kind, title: 't', detail: '{}', requested_at: '' })

// Seules les confirmations du tour en cours comptent.
assert.deepEqual(approvalsFor([req('1', 't1', 'confirmation'), req('2', 't2', 'confirmation'), req('3', 't1', 'question')], 't1').map((r) => r.id), ['1'])
assert.deepEqual(approvalsFor([req('1', 't1', 'confirmation')], null), [])

// Les réponses suivent le protocole du serveur ; jamais « approve_session » (global à l'application).
assert.equal(answerFor(true, 'ignorée'), 'approve')
assert.equal(answerFor(false, '  trop tôt '), 'deny: trop tôt')
assert.equal(answerFor(false, ''), 'deny')

assert.equal(undoSummary({ undone: ['a', 'b'], skipped: [] }), '2 changements annulés.')
assert.equal(undoSummary({ undone: ['a'], skipped: ['x : modifié'] }), '1 changement annulé ; 1 élément laissé car modifié depuis par quelqu’un d’autre.')
assert.equal(undoSummary({ undone: [], skipped: ['x', 'y'] }), 'Rien n’a été annulé ; 2 éléments laissés car modifiés depuis par quelqu’un d’autre.')
console.log('approvals : vérifié')
