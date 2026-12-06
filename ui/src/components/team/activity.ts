// Fil d'activité de l'espace d'équipe : phrases et fusion du direct. Aucun contenu, seulement qui a fait quoi.

export interface ActivityEntry {
  id: string
  at: string
  actor_id: string | null
  actor_name: string
  kind: string
  subject_type: string
  subject_id: string | null
  subject_name: string
  pipeline_id: string | null
}

const NATURE: Record<string, string> = {
  agent: "l'agent",
  pipeline: 'le pipeline',
  skill: 'la compétence',
  knowledge: 'la base de connaissance',
  task: "l'exécution",
  setting: 'un réglage',
  member: 'un membre',
  other: 'un élément',
}

const ACTION: Record<string, string> = { create: 'a créé', update: 'a modifié', delete: 'a supprimé', save: 'a enregistré', import: 'a importé', restore: 'a restauré' }

function subject(e: ActivityEntry): string {
  const nature = NATURE[e.subject_type] ?? NATURE.other
  return e.subject_name ? `${nature} « ${e.subject_name} »` : nature
}

/** Phrase française d'une ligne du fil (« Sara a lancé le pipeline « X » »). */
export function describe(e: ActivityEntry): string {
  const who = e.actor_name || 'Un membre'
  switch (e.kind) {
    case 'login': return `${who} s'est connecté`
    case 'join': return `${who} a rejoint l'espace`
    case 'invitation_create': return `${who} a créé une invitation`
    case 'invitation_revoke': return `${who} a révoqué une invitation`
    case 'group_create': return `${who} a créé un groupe`
    case 'group_delete': return `${who} a supprimé un groupe`
    case 'group_set_members': return `${who} a modifié les membres d'un groupe`
    case 'pipeline_access_set': return `${who} a modifié qui voit ${e.subject_name ? `le pipeline « ${e.subject_name} »` : 'un pipeline'}`
    case 'user_create': return `${who} a ajouté un membre`
    case 'user_update': return `${who} a modifié un membre`
    case 'user_reset_password': return `${who} a changé le mot de passe d'un membre`
    case 'pipeline_run': return `${who} a lancé ${e.subject_name ? `le pipeline « ${e.subject_name} »` : 'un pipeline'}`
    case 'task_cancel': return `${who} a arrêté ${e.subject_name ? `une exécution de « ${e.subject_name} »` : 'une exécution'}`
    case 'task_resume': return `${who} a repris ${e.subject_name ? `une exécution de « ${e.subject_name} »` : 'une exécution'}`
    case 'approval_decide': return `${who} a répondu à une demande de validation${e.subject_name ? ` de « ${e.subject_name} »` : ''}`
    case 'human_answer': return `${who} a répondu à une question d'un agent`
    case 'pipeline_delete':
    case 'pipeline_delete_full': return `${who} a supprimé ${e.subject_name ? `le pipeline « ${e.subject_name} »` : 'un pipeline'}`
    case 'pipeline_import_data': return `${who} a publié ${e.subject_name ? `le pipeline « ${e.subject_name} »` : 'un pipeline'} sur l'espace`
    case 'edge_add': return `${who} a relié deux agents d'un pipeline`
    case 'edge_update': return `${who} a modifié un lien d'un pipeline`
    case 'edge_delete': return `${who} a retiré un lien d'un pipeline`
    case 'pipeline_memory_add':
    case 'pipeline_memory_update':
    case 'pipeline_memory_delete':
    case 'pipeline_memory_clear': return `${who} a modifié la mémoire d'un pipeline`
    case 'agent_memory_add':
    case 'agent_memory_update':
    case 'agent_memory_delete':
    case 'agent_memory_clear': return `${who} a modifié la mémoire d'un agent`
  }
  // Écritures : « <entité>_<verbe> » (agent_update, pipeline_create…).
  const verb = e.kind.slice(e.kind.lastIndexOf('_') + 1)
  const action = ACTION[verb]
  return action ? `${who} ${action} ${subject(e)}` : `${who} a modifié ${subject(e)}`
}

/** Ajoute une entrée reçue en direct en tête, sans doublon, en gardant au plus `max` lignes. */
export function mergeLive(list: ActivityEntry[], entry: ActivityEntry, max: number): ActivityEntry[] {
  if (list.some((e) => e.id === entry.id)) return list
  return [entry, ...list].slice(0, max)
}
