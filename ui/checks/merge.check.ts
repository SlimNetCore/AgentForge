// Vérification de `mergeFields` (pas de lanceur de tests dans l'interface) :
//   node --experimental-strip-types ui/checks/merge.check.ts
import assert from 'node:assert/strict'

import { keepSame, mergeFields } from '../src/lib/merge.ts'

const base = { id: 'a', name: 'Dev', role: 'dev', system_prompt: 'v1', version: 1, updated_at: 't1', pos_x: 0, pos_y: 0 }

// Deux personnes, deux champs différents : les deux modifications sont conservées.
{
  const mine = { ...base, name: 'Développeur' }
  const theirs = { ...base, system_prompt: 'v2', version: 2, updated_at: 't2' }
  const { merged, conflicts } = mergeFields(base, mine, theirs)
  assert.deepEqual(merged, { ...base, name: 'Développeur', system_prompt: 'v2', version: 2, updated_at: 't2' })
  assert.deepEqual(conflicts, [])
}
// Le même champ : ma saisie reste, le champ est signalé.
{
  const mine = { ...base, system_prompt: 'le mien' }
  const theirs = { ...base, system_prompt: 'le sien', role: 'qa', version: 2 }
  const { merged, conflicts } = mergeFields(base, mine, theirs)
  assert.equal(merged.system_prompt, 'le mien')
  assert.equal(merged.role, 'qa')
  assert.equal(merged.version, 2)
  assert.deepEqual(conflicts, ['system_prompt'])
}
// La même valeur des deux côtés : rien à signaler.
{
  const { merged, conflicts } = mergeFields(base, { ...base, role: 'qa' }, { ...base, role: 'qa', version: 2 })
  assert.equal(merged.role, 'qa')
  assert.deepEqual(conflicts, [])
}
// Version, date et position viennent toujours du serveur, même si mon brouillon en porte d'anciennes.
{
  const mine = { ...base, name: 'X', pos_x: 0 }
  const theirs = { ...base, pos_x: 300, pos_y: 40, version: 5, updated_at: 't5' }
  const { merged, conflicts } = mergeFields(base, mine, theirs)
  assert.deepEqual([merged.pos_x, merged.pos_y, merged.version, merged.updated_at, merged.name], [300, 40, 5, 't5', 'X'])
  assert.deepEqual(conflicts, [])
}
// Rien de mon côté : je reçois sa version telle quelle.
assert.deepEqual(mergeFields(base, base, { ...base, name: 'Autre', version: 2 }).merged, { ...base, name: 'Autre', version: 2 })
console.log('mergeFields : 5 cas vérifiés')

// keepSame : une relecture identique garde les objets déjà affichés (les éditeurs ne se réinitialisent pas pour rien).
{
  const a = { id: '1', name: 'A' }
  const b = { id: '2', name: 'B' }
  const prev = [a, b]
  const next = keepSame(prev, [{ id: '1', name: 'A' }, { id: '2', name: 'B2' }])
  assert.equal(next[0], a)
  assert.notEqual(next[1], b)
  assert.equal(keepSame(prev, [{ id: '1', name: 'A' }, { id: '2', name: 'B' }]), prev)
  assert.equal(keepSame(undefined, 5), 5)
  console.log('keepSame : vérifié')
}
