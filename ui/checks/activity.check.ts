// Vérification du fil d'activité (phrases et fusion du direct) :
//   node --experimental-strip-types ui/checks/activity.check.ts
import assert from 'node:assert/strict'

import { describe, mergeLive, type ActivityEntry } from '../src/components/team/activity.ts'

const e = (kind: string, subject_type: string, subject_name = '', actor_name = 'Sara', id = kind + subject_name): ActivityEntry => ({ id, at: '2026-12-06T10:00:00Z', actor_id: 'u1', actor_name, kind, subject_type, subject_id: null, subject_name, pipeline_id: null })

assert.equal(describe(e('pipeline_run', 'pipeline', 'Support')), 'Sara a lancé le pipeline « Support »')
assert.equal(describe(e('pipeline_run', 'pipeline')), 'Sara a lancé un pipeline')
assert.equal(describe(e('task_cancel', 'task', 'Support', 'Amine')), 'Amine a arrêté une exécution de « Support »')
assert.equal(describe(e('task_resume', 'task', 'Support')), 'Sara a repris une exécution de « Support »')
assert.equal(describe(e('approval_decide', 'task', 'Support')), 'Sara a répondu à une demande de validation de « Support »')
assert.equal(describe(e('human_answer', 'task')), "Sara a répondu à une question d'un agent")
assert.equal(describe(e('login', 'member')), "Sara s'est connecté")
assert.equal(describe(e('agent_create', 'agent', 'Dev')), "Sara a créé l'agent « Dev »")
assert.equal(describe(e('agent_update', 'agent', 'Dev')), "Sara a modifié l'agent « Dev »")
assert.equal(describe(e('agent_delete', 'agent')), "Sara a supprimé l'agent", 'objet supprimé : sans nom')
assert.equal(describe(e('settings_set', 'setting')), 'Sara a modifié un réglage')
assert.equal(describe(e('skill_save', 'skill', 'Lire')), 'Sara a enregistré la compétence « Lire »')
assert.equal(describe(e('truc_inconnu', 'agent', 'X')), "Sara a modifié l'agent « X »", 'action inconnue : repli lisible')
assert.equal(describe(e('pipeline_delete_full', 'pipeline', 'Support')), 'Sara a supprimé le pipeline « Support »')
assert.equal(describe(e('pipeline_import_data', 'pipeline', 'Support')), "Sara a publié le pipeline « Support » sur l'espace")
assert.equal(describe(e('edge_delete', 'pipeline')), "Sara a retiré un lien d'un pipeline")
assert.equal(describe(e('pipeline_memory_delete', 'pipeline')), "Sara a modifié la mémoire d'un pipeline")
assert.equal(describe(e('agent_memory_delete', 'agent')), "Sara a modifié la mémoire d'un agent")
assert.equal(describe(e('join', 'member')), "Sara a rejoint l'espace")
assert.equal(describe(e('invitation_create', 'other')), 'Sara a créé une invitation')
assert.equal(describe(e('group_set_members', 'other')), "Sara a modifié les membres d'un groupe")
assert.equal(describe(e('pipeline_access_set', 'pipeline', 'Support')), 'Sara a modifié qui voit le pipeline « Support »')
assert.equal(describe(e('user_update', 'member')), 'Sara a modifié un membre')
assert.equal(describe(e('chose_create', 'other')), 'Sara a créé un élément', 'objet sans nature connue')
assert.equal(describe(e('login', 'member', '', '')), "Un membre s'est connecté", 'auteur sans nom')

const a = e('agent_create', 'agent', 'A', 'Sara', '1')
const b = e('agent_update', 'agent', 'A', 'Sara', '2')
const c = e('agent_update', 'agent', 'B', 'Sara', '3')
assert.deepEqual(mergeLive([], a, 5).map((x) => x.id), ['1'])
assert.deepEqual(mergeLive([a], b, 5).map((x) => x.id), ['2', '1'], 'le plus récent en tête')
assert.deepEqual(mergeLive([b, a], b, 5).map((x) => x.id), ['2', '1'], 'pas de doublon')
assert.deepEqual(mergeLive([b, a], c, 2).map((x) => x.id), ['3', '2'], 'plafonné')
console.log('activity.check ok')
