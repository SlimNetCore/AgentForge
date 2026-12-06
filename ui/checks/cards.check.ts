// Vérification des cartes d'actions de l'Assistant :
//   node --experimental-strip-types ui/checks/cards.check.ts
import assert from 'node:assert/strict'

import { cardsFromSteps, describeAction } from '../src/components/assistant/cards.ts'

const step = (seq: number, kind: string, name: string | null, content: string, is_error = false) => ({ id: `s${seq}`, task_id: 't', agent_id: 'a', seq, kind, name, content, is_error, created_at: '' })

// Chaque appel d'outil devient une carte, avec le résultat de son observation.
{
  const cards = cardsFromSteps([
    step(2, 'observation', 'create_agent', 'ok'),
    step(1, 'tool_call', 'create_agent', JSON.stringify({ name: 'Dev', role: 'code' })),
    step(3, 'tool_call', 'fs_read', '{"path":"a"}'),
    step(4, 'observation', 'fs_read', 'introuvable', true),
    step(5, 'tool_call', 'create_pipeline', '{"name":"Revue"}'),
  ])
  assert.deepEqual(cards.map((c) => [c.name, c.label, c.result, c.isError]), [
    ['create_agent', 'Agent « Dev » (code) créé', 'ok', false],
    ['fs_read', 'fs_read', 'introuvable', true],
    // Pas encore d'observation : l'action est en cours.
    ['create_pipeline', 'Pipeline « Revue » créé', null, false],
  ])
}
// Une observation d'un autre outil n'est pas attribuée à tort.
assert.equal(cardsFromSteps([step(1, 'tool_call', 'a_tool', '{}'), step(2, 'observation', 'b_tool', 'x')])[0].result, null)
assert.equal(describeAction('link_agents', '{"from":"A","to":"B"}'), 'Lien delegation : A → B')
assert.equal(describeAction('create_agent', 'pas du json'), 'Agent «  » créé')
console.log('cartes d’actions : vérifiées')
