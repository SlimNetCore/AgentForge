// Vérification de la zone de saisie de l'Assistant (mentions @ et commandes /) :
//   node --experimental-strip-types ui/checks/composer.check.ts
import assert from 'node:assert/strict'

import { COMMANDS, commandMessage, detectTrigger, filterMentionItems, insertMention, parseCommand } from '../src/components/assistant/composer.ts'

// Déclencheurs : @ n'importe où après un espace, / seulement en tout début.
assert.deepEqual(detectTrigger('Regarde @rev', 12), { kind: '@', query: 'rev', start: 8 })
assert.deepEqual(detectTrigger('@', 1), { kind: '@', query: '', start: 0 })
assert.deepEqual(detectTrigger('/exp', 4), { kind: '/', query: 'exp', start: 0 })
assert.equal(detectTrigger('écris à a@b.fr', 14), null, 'une adresse e-mail n’est pas une mention')
assert.equal(detectTrigger('voir /exp', 9), null, '/ hors début ignoré')
assert.equal(detectTrigger('@rev suite', 10), null, 'le curseur n’est plus dans la mention')
assert.deepEqual(detectTrigger('a @x b', 4), { kind: '@', query: 'x', start: 2 })

// Filtre : accents et casse ignorés, début de mot d'abord, 8 au plus.
const items = ['Relecteur sécurité', 'Rédacteur', 'Revue de code', 'Testeur', ...Array.from({ length: 12 }, (_, i) => `Revue ${i}`)].map((label) => ({ label }))
assert.deepEqual(filterMentionItems('securite', items).map((i) => i.label), ['Relecteur sécurité'])
assert.deepEqual(filterMentionItems('red', items).map((i) => i.label), ['Rédacteur'])
assert.equal(filterMentionItems('', items).length, 8)
assert.equal(filterMentionItems('revue', items)[0].label, 'Revue de code')
assert.deepEqual(filterMentionItems('zzz', items), [])

// Insertion : le mot déclencheur est remplacé, le curseur se place après.
assert.deepEqual(insertMention('Regarde @rev suite', { kind: '@', query: 'rev', start: 8 }, 12, 'Revue de code'), { text: 'Regarde @Revue de code  suite', caret: 23 })

// Commandes.
assert.deepEqual(COMMANDS.map((c) => c.name), ['nouveau', 'expliquer', 'optimiser', 'auditer'])
const exp = COMMANDS.find((c) => c.name === 'expliquer')!
assert.equal(commandMessage(exp, [], '').ok, false, 'expliquer exige un élément joint')
const ok = commandMessage(exp, [{ kind: 'pipeline', id: 'p', label: 'Revue' }], '')
assert.ok(ok.ok && ok.text.includes('« Revue »'))
const nouveau = COMMANDS.find((c) => c.name === 'nouveau')!
assert.equal(commandMessage(nouveau, [], '  ').ok, false)
assert.ok(commandMessage(nouveau, [], 'trier mes mails').ok)
const audit = COMMANDS.find((c) => c.name === 'auditer')!
assert.ok(commandMessage(audit, [], '').ok, 'auditer fonctionne sans mention (tous les pipelines)')
console.log('composer : vérifié')

assert.equal(parseCommand('/etc/hosts est-il modifié ?'), null, 'un chemin n’est pas une commande')
assert.equal(parseCommand('/expliquer @Revue')?.command.name, 'expliquer')
assert.equal(parseCommand('/nouveau  trier mes mails')?.arg, 'trier mes mails')
