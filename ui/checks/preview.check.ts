// Vérification de l'aperçu du pipeline en construction (cible et mise en page) :
//   node --experimental-strip-types ui/checks/preview.check.ts
import assert from 'node:assert/strict'

import { layoutPreview, previewTarget } from '../src/components/assistant/preview.ts'

const card = (name: string, args: Record<string, unknown>) => ({ id: name + JSON.stringify(args), name, label: name, args: JSON.stringify(args), result: 'ok', isError: false })

// Cible : le dernier pipeline cité, par nom (création) ou par la clé « pipeline » (ajout, lien, mode, description).
assert.equal(previewTarget([]), null)
assert.equal(previewTarget([card('create_agent', { name: 'X' })]), null, 'aucun pipeline cité')
assert.equal(previewTarget([card('create_pipeline', { name: 'Support' })]), 'Support')
assert.equal(previewTarget([card('create_pipeline', { name: 'A' }), card('create_pipeline', { name: 'B' }), card('link_agents', { pipeline: 'A', from: 'x', to: 'y', kind: 'delegation' })]), 'A', 'le plus récent gagne')
assert.equal(previewTarget([card('create_pipeline', { name: 'A' }), card('platform_overview', {})]), 'A', 'un outil sans pipeline ne change pas la cible')
assert.equal(previewTarget([{ ...card('create_pipeline', { name: 'A' }), args: 'pas du JSON' }]), null, 'arguments illisibles')
assert.equal(previewTarget([card('create_pipeline', { name: 'A' }), { ...card('create_pipeline', { name: 'B' }), isError: true, result: 'échec' }]), 'A', 'une création en échec ne change pas la cible')

// Mise en page : colonnes par profondeur.
const e = (from: string, to: string, kind = 'delegation') => ({ from, to, kind })
const chain = layoutPreview(['a', 'b', 'c'], [e('a', 'b'), e('b', 'c')])
const x = (id: string) => chain.nodes.find((n) => n.id === id)!.x
assert.ok(x('a') < x('b') && x('b') < x('c'), 'chaîne de gauche à droite')
assert.equal(chain.edges.length, 2)

const cycle = layoutPreview(['a', 'b'], [e('a', 'b'), e('b', 'a', 'loop')])
assert.equal(cycle.nodes.length, 2, 'un cycle ne bloque pas')
assert.equal(new Set(cycle.nodes.map((n) => `${n.x},${n.y}`)).size, 2, 'jamais deux agents au même endroit')

const alone = layoutPreview(['a', 'b', 'z'], [e('a', 'b')])
assert.equal(alone.nodes.length, 3, 'un agent isolé est affiché')
assert.equal(new Set(alone.nodes.map((n) => `${n.x},${n.y}`)).size, 3)

const empty = layoutPreview([], [])
assert.deepEqual(empty.nodes, [])
assert.equal(layoutPreview(['a'], [e('a', 'fantome')]).edges.length, 0, 'un lien vers un agent absent est ignoré')

// Deux branches parallèles : même colonne, lignes différentes.
const fan = layoutPreview(['a', 'b', 'c'], [e('a', 'b', 'parallel'), e('a', 'c', 'parallel')])
const f = (id: string) => fan.nodes.find((n) => n.id === id)!
assert.equal(f('b').x, f('c').x)
assert.notEqual(f('b').y, f('c').y)
console.log('aperçu : vérifié')
