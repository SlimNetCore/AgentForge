// Vérification des fonctions pures du chat de connaissance :
//   node --experimental-strip-types ui/checks/chat.check.ts
import assert from 'node:assert/strict'

import { keepRecent, regenerateSource, setFeedback, toMarkdown, truncateForEdit, type ChatMsg } from '../src/components/chat/chat.ts'

const cite = (i: number, path: string, a: number, b: number) => ({ kb_id: 'kb', index: i, path, start_line: a, end_line: b, snippet: 'SECRET_CODE_SNIPPET' })
const conv: ChatMsg[] = [
  { role: 'user', content: 'Q1' },
  { role: 'assistant', content: 'R1 [1]', citations: [cite(1, 'docs/a.md', 3, 9)] },
  { role: 'user', content: 'Q2' },
  { role: 'assistant', content: 'R2' },
]

// Modifier un message : on retire ce message et tout ce qui suit, on rend sa question.
assert.deepEqual(truncateForEdit(conv, 2), { msgs: conv.slice(0, 2), question: 'Q2' })
assert.deepEqual(truncateForEdit(conv, 0), { msgs: [], question: 'Q1' }, 'au début : tout est retiré')
assert.deepEqual(truncateForEdit(conv, 3), null, 'seule une question se modifie')
assert.equal(truncateForEdit(conv, 9), null, 'indice hors limites')

// Régénérer : dernière question, réponse retirée.
assert.deepEqual(regenerateSource(conv), { msgs: conv.slice(0, 2), question: 'Q2' })
assert.equal(regenerateSource([{ role: 'user', content: 'Q' }]), null, 'sans réponse : rien à régénérer')
assert.equal(regenerateSource([]), null)

// Notes : cliquer deux fois retire la note ; l'original n'est pas modifié.
const up = setFeedback(conv, 3, 'up')
assert.equal(up[3].feedback, 'up')
assert.equal(conv[3].feedback, undefined)
assert.equal(setFeedback(up, 3, 'up')[3].feedback, undefined, 'même note : retirée')
assert.equal(setFeedback(up, 3, 'down')[3].feedback, 'down')
assert.deepEqual(setFeedback(conv, 0, 'up'), conv, 'on ne note que les réponses')

// Export Markdown : questions, réponses, sources sans extraits, notes.
const md = toMarkdown('Mon titre', 'Agent doc', [...up.slice(0, 3), { ...up[3], feedback: 'down' }])
assert.match(md, /^# Mon titre/)
assert.match(md, /Agent doc/)
assert.match(md, /\*\*Question\*\*\s+Q1/)
assert.match(md, /R1 \[1\]/)
assert.match(md, /docs\/a\.md \(lignes 3-9\)/)
assert.match(md, /👎/)
assert.doesNotMatch(md, /SECRET_CODE_SNIPPET/, 'jamais d’extrait de code')
assert.match(toMarkdown('', 'Agent', conv), /^# Conversation/, 'titre vide')
assert.match(toMarkdown('T', 'A', []), /^# T/, 'conversation vide')

// Historique : les plus récentes d'abord, 30 au plus.
const many = Array.from({ length: 35 }, (_, i) => ({ id: `c${i}`, updated: i }))
const kept = keepRecent(many, 30)
assert.equal(kept.length, 30)
assert.equal(kept[0].id, 'c34')
assert.equal(kept[29].id, 'c5')

console.log('chat.check : ok')
