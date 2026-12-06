// Backend simulé, actif UNIQUEMENT en développement quand l'app tourne dans un navigateur
// ordinaire (hors Tauri) : permet de développer et vérifier l'IHM sans le backend Rust.
import type { Channel } from '@tauri-apps/api/core'
import { emit } from '@tauri-apps/api/event'
import { mockIPC } from '@tauri-apps/api/mocks'

import type { AssistantSession, AssistantTurn } from './api'
import type {
  IndexProgress,
  AgentStep,
  AgentOptions,
  HumanRequest,
  PendingApproval,
  AgentMemory,
  Version,
  Agent,
  AgentMessage,
  BusEvent,
  ChatEvent,
  KnowledgeBase,
  Pipeline,
  PipelineEdge,
  Skill,
  Task,
} from './types'

type Args = Record<string, unknown>

const now = () => new Date().toISOString()
let counter = 100
/** État du pipeline au format d'une version (comme le moteur : positions neutralisées). */
function pipelineSnapshot(pipelineId: string): string {
  const ids = [...(db.members[pipelineId] ?? [])].sort()
  return JSON.stringify({
    pipeline: db.pipelines.find((p) => p.id === pipelineId),
    agent_ids: ids,
    edges: db.edges.filter((e) => e.pipeline_id === pipelineId),
    agents: ids.flatMap((id) => {
      const agent = db.agents.find((x) => x.id === id)
      return agent ? [{ agent: { ...agent, pos_x: 0, pos_y: 0 }, tools: db.agentTools[id] ?? null, connections: db.agentConnections[id] ?? [], options: db.agentOptions[id] ?? {}, skills: [] }] : []
    }),
    settings: {},
  })
}

/** Enregistre une version numérotée ; un contenu identique à la dernière la réutilise (et la renomme). */
function saveVersion(entityType: string, entityId: string, label: string, content: string): Version {
  const last = db.versions.find((v) => v.entity_type === entityType && v.entity_id === entityId)
  if (last && last.content === content) {
    if (label) last.label = label
    return last
  }
  const v: Version = { id: nid('v'), entity_type: entityType, entity_id: entityId, label, number: (last?.number ?? 0) + 1, content, created_at: now() }
  db.versions.unshift(v)
  return v
}

let armed = false
const nid = (p: string) => `${p}-${++counter}`
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))

const agent = (id: string, name: string, role: string, x: number, y: number, provider: Agent['provider'] = 'ollama'): Agent => ({
  id, name, role, provider, model: provider === 'anthropic' ? 'claude-sonnet-5-5' : 'qwen2.5-coder',
  system_prompt: `Tu es ${name}, ${role}. Travaille avec rigueur.`, temperature: 0.2, max_iterations: 8,
  pos_x: x, pos_y: y, created_at: now(), updated_at: now(),
})

/** Conversations du chat de connaissance (démonstration) : les miennes et celle d'une collègue. */
const mockActivity = [
  { id: 'a3', at: new Date(Date.now() - 120_000).toISOString(), actor_id: 'u2', actor_name: 'Amine', kind: 'pipeline_run', subject_type: 'pipeline', subject_id: 'p1', subject_name: 'Support', pipeline_id: 'p1' },
  { id: 'a2', at: new Date(Date.now() - 900_000).toISOString(), actor_id: 'u1', actor_name: 'Sara', kind: 'agent_update', subject_type: 'agent', subject_id: 'ag1', subject_name: 'Rédacteur', pipeline_id: null },
  { id: 'a1', at: new Date(Date.now() - 3_600_000).toISOString(), actor_id: 'u1', actor_name: 'Sara', kind: 'login', subject_type: 'member', subject_id: null, subject_name: '', pipeline_id: null },
]
const kbConvs: { id: string; owner: string; agent_id: string; title: string; shared: boolean; data: string; created_at: string; updated_at: string }[] = []
const kbConvShared = (agentId: string) => ({
  conversation: { id: 'kc-partagee', owner: 'sara', agent_id: agentId, title: 'Comment déployer en production ?', shared: true, created_at: now(), updated_at: now(),
    data: JSON.stringify({ msgs: [{ role: 'user', content: 'Comment déployer en production ?' }, { role: 'assistant', content: 'Lancez `kubectl apply -f deploy.yaml` [1].', citations: [{ kb_id: 'kb-1', index: 1, path: 'docs/deploiement.md', start_line: 1, end_line: 12, snippet: '# Déploiement' }] }] }) },
  owner_name: 'Sara',
})

const db = {
  agents: [
    agent('a-po', 'Alice', 'Product Owner / Raffineur', 40, 120, 'anthropic'),
    agent('a-dev', 'Dev Rust', 'Développeur Rust', 380, 40),
    agent('a-rev', 'Reviewer', 'Reviewer Sécurité', 720, 40, 'anthropic'),
    agent('a-qa', 'QA', 'Ingénieur QA', 380, 240),
  ] as Agent[],
  pipelines: [
    { id: 'p-1', name: 'Jira → MR', description: 'Affinage, dev, revue croisée, merge request', enabled: true,
      trigger: { type: 'jira_poll', jql: 'project = PROJ AND status = "To Do"', interval_secs: 60 }, created_at: now() },
  ] as Pipeline[],
  members: { 'p-1': ['a-po', 'a-dev', 'a-rev', 'a-qa'] } as Record<string, string[]>,
  edges: [
    { id: 'e-1', pipeline_id: 'p-1', from_agent_id: 'a-po', to_agent_id: 'a-dev', kind: 'delegation', max_iterations: 1 },
    { id: 'e-2', pipeline_id: 'p-1', from_agent_id: 'a-po', to_agent_id: 'a-qa', kind: 'parallel', max_iterations: 1 },
    { id: 'e-3', pipeline_id: 'p-1', from_agent_id: 'a-dev', to_agent_id: 'a-rev', kind: 'review', max_iterations: 3 },
  ] as PipelineEdge[],
  skills: [
    { id: 's-1', name: 'revue_securite', description: 'Checklist de revue sécurité', origin: 'static', status: 'approved', agent_id: null,
      content: '---\nname: revue_securite\ndescription: Checklist de revue sécurité\nallowed-tools:\n  - pr_diff\n---\n\n1. Vérifier les entrées non fiables\n2. Chercher les secrets en clair', created_at: now() },
    { id: 's-2', name: 'learned_skill_fix_borrow_checker', description: 'Résoudre les erreurs de borrow checker', origin: 'learned', status: 'pending', agent_id: 'a-dev',
      content: '---\nname: learned_skill_fix_borrow_checker\ndescription: Résoudre les erreurs de borrow checker\n---\n\n1. Lire le message du compilateur\n2. Réduire la portée des emprunts', created_at: now() },
  ] as Skill[],
  assigned: { 'a-dev': ['s-1'] } as Record<string, string[]>,
  tasks: [
    { id: 't-1', pipeline_id: 'p-1', agent_id: null, title: 'Ajouter le endpoint /health', external_ref: 'PROJ-101', status: 'succeeded',
      input: {}, output: { outputs: { Reviewer: 'APPROVED' } }, error: null, created_at: now(), finished_at: now() },
    { id: 't-2', pipeline_id: 'p-1', agent_id: null, title: 'Corriger la fuite mémoire du cache', external_ref: 'PROJ-102', status: 'failed',
      input: {}, output: null, error: 'review loop between Dev Rust and Reviewer not approved after 3 iteration(s)', created_at: now(), finished_at: now() },
  ] as Task[],
  messages: {} as Record<string, AgentMessage[]>,
  steps: {} as Record<string, AgentStep[]>,
  agentTools: {} as Record<string, string[]>,
  agentConnections: {} as Record<string, string[]>,
  kbAgents: {} as Record<string, string[]>,
  agentOptions: {} as Record<string, AgentOptions>,
  human: [
    { id: 'h-1', task_id: 't-2', agent_id: 'a-dev', kind: 'confirmation', title: 'git_push', detail: '{\n  "branch": "fix/cache-leak",\n  "remote": "origin"\n}', requested_at: new Date(Date.now() - 9 * 60000).toISOString() },
    { id: 'h-2', task_id: 't-1', agent_id: 'a-po', kind: 'question', title: 'Le endpoint /health doit-il vérifier la base de données ?', detail: 'Sans réponse, je me limite à un 200 statique.', requested_at: new Date(Date.now() - 3 * 60000).toISOString() },
  ] as HumanRequest[],
  approvals: [
    { task_id: 't-1', from_agent_id: 'a-po', to_agent_id: 'a-dev', content: 'Spécification : une route GET /health qui répond 200 avec la version et l’état de la base.', requested_at: new Date(Date.now() - 6 * 60000).toISOString() },
  ] as PendingApproval[],
  versions: [] as Version[],
  taskVersions: {} as Record<string, string>,
  memories: [{ id: 'mem-1', agent_id: 'a-dev', content: 'Le projet utilise des tests d’intégration avec une base en mémoire.', created_at: now() }] as AgentMemory[],
  library: { url: '', synced_at: null as string | null },
  pipelineMemories: [
    { id: 'pm-1', pipeline_id: 'p-1', content: 'La branche principale est protégée : toute modification passe par une MR.', author: 'Alice', task_id: 't-1', created_at: now() },
    { id: 'pm-2', pipeline_id: 'p-1', content: 'Les tests d’intégration exigent Docker démarré.', author: 'QA', task_id: 't-1', created_at: now() },
    { id: 'pm-3', pipeline_id: 'p-1', content: 'Les tickets du projet PAY sont toujours prioritaires.', author: 'Vous', task_id: null, created_at: now() },
  ],
  kbs: [
    { id: 'kb-1', name: 'Documentation interne', scope: 'agent', owner_id: 'a-dev', source: { type: 'folder', path: 'C:/docs/interne' },
      embedding_model: 'ollama:nomic-embed-text', dimension: 768, created_at: now() },
  ] as KnowledgeBase[],
  settings: {
    jira: { base_url: 'https://acme.atlassian.net', email: 'bot@acme.io' },
    quotas: { max_concurrent_pipelines: 4, auto_approve_skills: false },
    connections: { items: [{ id: 'c-gh', name: 'Dépôt du site', kind: 'github', repo: 'acme/site' }, { id: 'c-local', name: 'Brouillons', kind: 'local_folder', path: 'C:/brouillons' }, { id: 'c-file', name: 'Cahier des charges', kind: 'file', path: 'C:/docs/cahier.pdf' }] },
  } as Record<string, unknown>,
  secrets: new Set<string>(['llm:anthropic']),
}

function message(from: string, to: string, kind: AgentMessage['kind'], summary: string, taskId: string): AgentMessage {
  const m: AgentMessage = { id: nid('m'), task_id: taskId, from_agent_id: from, to_agent_id: to, kind, summary, content: `${summary}\n\n(contenu détaillé simulé)`, created_at: now() }
  ;(db.messages[taskId] ??= []).push(m)
  return m
}

let seq = 0
function step(taskId: string, agentId: string, kind: string, content: string, name: string | null = null, isError = false): AgentStep {
  const x: AgentStep = { id: nid('st'), task_id: taskId, agent_id: agentId, seq: ++seq, kind, name, content, is_error: isError, created_at: now() }
  ;(db.steps[taskId] ??= []).push(x)
  return x
}

const bus = (e: BusEvent) => emit('forge:event', e)

/** Conversations de l'Assistant (aperçu : en mémoire). */
const assistant = { sessions: [] as AssistantSession[], turns: {} as Record<string, AssistantTurn[]> }
/** Conversation d'une collègue, partagée en lecture (aperçu). */
const sharedDemo: AssistantSession = { id: 'as-partagee', owner: 'sara', title: 'Revue du pipeline Support', provider: 'gemini', model: 'gemini-3.5-flash', mode: 'ask', shared: true, running_task: null, created_at: now(), updated_at: now() }
const sharedDemoTurns: AssistantTurn[] = [
  { id: 'sd1', session_id: 'as-partagee', seq: 1, role: 'user', content: 'Crée un pipeline de tri des tickets de support.', task_id: null, error: false, undone: false, changes: 0, created_at: now() },
  { id: 'sd2', session_id: 'as-partagee', seq: 2, role: 'assistant', content: 'Le pipeline « Tri du support » est prêt : un agent classe, un second rédige la réponse.', task_id: null, error: false, undone: false, changes: 0, created_at: now() },
]
/** Réponses aux demandes d'accord de l'Assistant (aperçu) : id de la demande → résolution. */
const approvalWaiters = new Map<string, (answer: string) => void>()
const addTurn = (sessionId: string, role: 'user' | 'assistant', content: string, taskId: string | null, error = false) => {
  const list = (assistant.turns[sessionId] ??= [])
  list.push({ id: nid('turn'), session_id: sessionId, seq: list.length + 1, role, content, task_id: taskId, error, undone: false, changes: 0, created_at: now() })
  const s = assistant.sessions.find((x) => x.id === sessionId)
  if (s) s.updated_at = now()
}

/** Simule l'exécution d'un pipeline en parcourant ses arêtes. */
async function simulateRun(task: Task) {
  const edges = db.edges.filter((e) => e.pipeline_id === task.pipeline_id)
  const started = new Set<string>()
  const start = async (id: string) => {
    if (started.has(id)) return
    started.add(id)
    await bus({ type: 'node_started', task_id: task.id, agent_id: id })
    await sleep(500)
    const first = started.size === 1
    await bus({ type: 'step', step: step(task.id, id, 'input', first ? 'Produire une histoire pour enfants.' : '# Tâche\nProduire une histoire pour enfants.\n\n# Sortie de Alice\nIl etait une fois un petit lapin qui manjait des carrote dans le jardin.') })
    await sleep(300)
    await bus({ type: 'step', step: step(task.id, id, 'plan', '1. Lire le ticket\n2. Explorer le dépôt\n3. Implémenter et tester') })
    await sleep(400)
    await bus({ type: 'step', step: step(task.id, id, 'decision', first ? 'Structurer le livre en 3 chapitres.\n\n**Pourquoi :** public enfant, lecture courte.' : 'Corriger l’orthographe sans changer l’intrigue.\n\n**Pourquoi :** respecter la voix de l’auteur.') })
    await sleep(300)
    await bus({ type: 'step', step: step(task.id, id, 'tool_call', '{\n  "path": "src/export.rs"\n}', 'fs_read') })
    await sleep(400)
    await bus({ type: 'step', step: step(task.id, id, 'observation', first ? 'illustration créée : images/lapin.png (1024×768 px, 41 Ko)' : 'pub fn export_csv() { /* … */ }', first ? 'svg_to_png' : 'fs_read') })
    await sleep(400)
    for (const part of ['Il était ', 'une fois ', 'un petit ', 'lapin…']) {
      await bus({ type: 'delta', task_id: task.id, agent_id: id, text: part })
      await sleep(250)
    }
    await bus({ type: 'step', step: step(task.id, id, 'usage', JSON.stringify({ provider: 'anthropic', model: 'claude-sonnet-5-5', input_tokens: 1840, output_tokens: 960, cost_usd: 0.02 })) })
    await bus({ type: 'step', step: step(task.id, id, 'final', first ? '# Le petit lapin\n\nIl etait une fois un petit lapin qui manjait des carrote dans le jardin.\n\nUn jour, il vit un renard.\n\nChapitre 2\nLe renard avait faim.\n\nChapitre 3\nIls devinrent amis.' : '# Le petit lapin\n\nIl était une fois un petit lapin qui mangeait des carottes dans le jardin.\n\nUn jour, il vit un renard.\n\nChapitre 2\nLe renard avait très faim.\n\nChapitre 3\nIls devinrent amis.\n\nChapitre 4\nFin heureuse.') })
  }
  for (const e of edges) {
    await start(e.from_agent_id)
    if (e.kind === 'review') {
      await start(e.to_agent_id)
      await bus({ type: 'message', message: message(e.from_agent_id, e.to_agent_id, 'request', 'Demande de revue (itération 1)', task.id) })
      await sleep(900)
      await bus({ type: 'message', message: message(e.to_agent_id, e.from_agent_id, 'rejection', 'REJECTED : manque un test sur le cas limite', task.id) })
      await sleep(900)
      await bus({ type: 'message', message: message(e.from_agent_id, e.to_agent_id, 'request', 'Demande de revue (itération 2)', task.id) })
      await sleep(900)
      await bus({ type: 'message', message: message(e.to_agent_id, e.from_agent_id, 'approval', 'APPROVED : OK pour merge', task.id) })
    } else {
      await bus({ type: 'message', message: message(e.from_agent_id, e.to_agent_id, 'spec', 'Spécifications et critères d’acceptation', task.id) })
    }
    await sleep(800)
    await bus({ type: 'node_finished', task_id: task.id, agent_id: e.from_agent_id, success: true })
  }
  for (const id of started) await bus({ type: 'node_finished', task_id: task.id, agent_id: id, success: true })
  task.status = 'succeeded'
  task.output = { final: 'Export CSV implémenté, tests verts, MR prête.' }
  task.finished_at = now()
  await bus({ type: 'task_finished', task_id: task.id, status: 'succeeded' })
}

async function simulateIndex(ch: Channel<IndexProgress> | undefined) {
  for (const done of [0, 4, 9, 12]) {
    ch?.onmessage({ phase: done === 0 ? 'scan' : 'index', files_total: 12, files_done: done, files_indexed: done, chunks_added: done * 7, files_per_second: 40 })
    await sleep(250)
  }
  return { files_indexed: 12, files_unchanged: 0, files_removed: 0, chunks_added: 87, files_skipped: [], files_ocr: [], seconds: 0.8, cancelled: false }
}

async function simulateChat(question: string, channel: Channel<ChatEvent>): Promise<string> {
  const send = (e: ChatEvent) => channel.onmessage(e)
  send({ type: 'sources', citations: [
    { kb_id: 'kb-1', index: 1, path: 'docs/deploiement.md', start_line: 1, end_line: 12, snippet: '# Déploiement\nPour déployer, lancer la commande kubectl apply sur le cluster production.' },
    { kb_id: 'kb-1', index: 2, path: 'src/deploy.rs', start_line: 40, end_line: 58, snippet: 'pub async fn deploy(cluster: &str) -> Result<()> {\n    kubectl_apply(cluster).await' },
  ] })
  const answer = `Pour répondre à « ${question} » :\n\n1. Lancez \`kubectl apply -f deploy.yaml\` sur le cluster de production [1].\n2. La fonction \`deploy\` automatise ces étapes [2].\n\n\`\`\`bash\nkubectl apply -f deploy.yaml\n\`\`\``
  for (const part of answer.match(/.{1,12}/gs) ?? []) {
    send({ type: 'delta', text: part })
    await sleep(25)
  }
  send({ type: 'done' })
  return answer
}

function handle(cmd: string, a: Args = {}): unknown {
  switch (cmd) {
    case 'agent_list': return db.agents
    case 'agent_get': return db.agents.find((o) => o.id === a.id)
    case 'agent_move': db.agents = db.agents.map((o) => (o.id === a.id ? { ...o, pos_x: a.posX as number, pos_y: a.posY as number } : o)); return null
    case 'agent_create': { const x = { ...(a.agent as Agent), id: nid('a') }; db.agents.push(x); return x }
    case 'agent_update': { const x = a.agent as Agent; const prev = db.agents.find((o) => o.id === x.id); if (prev) saveVersion('agent', x.id, '', JSON.stringify(prev)); db.agents = db.agents.map((o) => (o.id === x.id ? x : o)); return x }
    case 'agent_delete': db.agents = db.agents.filter((x) => x.id !== a.id); return null

    case 'skill_list': return db.skills
    case 'skill_list_for_agent': return db.skills.filter((s) => s.status === 'approved' && (s.agent_id === a.agentId || db.assigned[a.agentId as string]?.includes(s.id)))
    case 'skill_create': { const s = { ...(a.skill as Skill), id: nid('s') }; db.skills.push(s); return s }
    case 'skill_delete': db.skills = db.skills.filter((s) => s.id !== a.id); return null
    case 'skill_set_status': db.skills = db.skills.map((s) => (s.id === a.id ? { ...s, status: a.status as Skill['status'] } : s)); return null
    case 'skill_assign': (db.assigned[a.agentId as string] ??= []).push(a.skillId as string); return null
    case 'skill_unassign': db.assigned[a.agentId as string] = (db.assigned[a.agentId as string] ?? []).filter((i) => i !== a.skillId); return null

    case 'pipeline_list': return db.pipelines
    case 'pipeline_detail': return { pipeline: db.pipelines.find((p) => p.id === a.id), agent_ids: db.members[a.id as string] ?? [], edges: db.edges.filter((e) => e.pipeline_id === a.id) }
    case 'pipeline_create': { const p: Pipeline = { id: nid('p'), name: a.name as string, description: a.description as string, enabled: true, trigger: a.trigger, created_at: now() }; db.pipelines.push(p); db.members[p.id] = []; return p }
    case 'pipeline_update': { const p = a.pipeline as Pipeline; db.pipelines = db.pipelines.map((o) => (o.id === p.id ? p : o)); return p }
    case 'pipeline_delete': db.pipelines = db.pipelines.filter((p) => p.id !== a.id); return null
    case 'pipeline_agent_add': { const m = (db.members[a.pipelineId as string] ??= []); if (!m.includes(a.agentId as string)) m.push(a.agentId as string); return null }
    case 'pipeline_agent_remove': db.members[a.pipelineId as string] = (db.members[a.pipelineId as string] ?? []).filter((i) => i !== a.agentId); db.edges = db.edges.filter((e) => !(e.pipeline_id === a.pipelineId && (e.from_agent_id === a.agentId || e.to_agent_id === a.agentId))); return null
    case 'edge_add': {
      const e: PipelineEdge = { id: nid('e'), pipeline_id: a.pipelineId as string, from_agent_id: a.fromAgentId as string, to_agent_id: a.toAgentId as string, kind: a.kind as PipelineEdge['kind'], max_iterations: a.maxIterations as number }
      db.edges.push(e)
      for (const id of [e.from_agent_id, e.to_agent_id]) { const m = (db.members[e.pipeline_id] ??= []); if (!m.includes(id)) m.push(id) }
      return e
    }
    case 'edge_delete': db.edges = db.edges.filter((e) => e.id !== a.id); return null
    case 'pipeline_run': {
      const t: Task = { id: nid('t'), pipeline_id: a.pipelineId as string, agent_id: null, title: a.title as string, external_ref: null, status: 'running', input: { input: a.input }, output: null, error: null, created_at: now(), finished_at: null }
      db.tasks.unshift(t)
      db.taskVersions[t.id] = saveVersion('pipeline', t.pipeline_id as string, '', pipelineSnapshot(t.pipeline_id as string)).id
      void simulateRun(t)
      if (armed) {
        // Simulation du débogueur : un point d'arrêt se présente peu après le lancement.
        armed = false
        setTimeout(() => {
          db.human = [...db.human, { id: `h-bp-${db.human.length}`, task_id: t.id, agent_id: 'a-dev', kind: 'breakpoint', title: 'Pas à pas : avant « Dev Rust »', detail: 'Tâche : ajouter l’export CSV.\n\nSortie de Alice :\nSpécification : une route GET /export.csv…', requested_at: new Date().toISOString() }]
          void bus({ type: 'human', task_id: t.id, agent_id: 'a-dev', pending: true })
        }, 800)
      }
      return t
    }

    case 'task_list': return db.tasks
    case 'skill_update': { const sk = db.skills.find((x) => x.id === a.id); if (sk) sk.content = a.content as string; return sk }
    case 'pipeline_export_preview': return [
      { path: '.claude/agents/dev-rust.md', content: `---
name: "dev-rust"
description: "Développeur Rust"
tools: Read, Glob, Grep
---

# Dev Rust

Tu es un développeur Rust.
` },
      { path: '.claude/commands/jira-mr.md', content: `---
description: "Du ticket à la MR"
---

Tâche : $ARGUMENTS
` },
    ]
    case 'package_preview': return JSON.stringify({ format: 'agentforge-pipeline', version: 1 }, null, 2)
    case 'assistant_session_list': return [...assistant.sessions].sort((x, y) => y.updated_at.localeCompare(x.updated_at))
    case 'assistant_session_get': {
      const session = assistant.sessions.find((x) => x.id === a.sessionId)
      if (!session) throw 'introuvable'
      return { session, turns: assistant.turns[session.id] ?? [] }
    }
    case 'assistant_session_create':
    case 'assistant_session_import': {
      const s: AssistantSession = { id: nid('as'), owner: '', title: (a.title as string | undefined) ?? '', provider: a.provider as AssistantSession['provider'], model: a.model as string, mode: (a.mode as AssistantSession['mode'] | null) ?? 'ask', shared: false, running_task: null, created_at: now(), updated_at: now() }
      assistant.sessions.push(s)
      for (const t of (a.turns as { role: 'user' | 'assistant'; content: string; error: boolean }[] | undefined) ?? []) addTurn(s.id, t.role, t.content, null, t.error)
      return s
    }
    case 'assistant_session_update': {
      const s = assistant.sessions.find((x) => x.id === a.sessionId)
      if (!s) throw 'introuvable'
      if (typeof a.title === 'string') s.title = a.title
      if (typeof a.provider === 'string') s.provider = a.provider as AssistantSession['provider']
      if (typeof a.model === 'string') s.model = a.model
      if (typeof a.mode === 'string') s.mode = a.mode as AssistantSession['mode']
      return s
    }
    case 'assistant_session_share': {
      const s = assistant.sessions.find((x) => x.id === a.sessionId)
      if (!s) throw 'introuvable'
      s.shared = a.shared === true
      return s
    }
    case 'assistant_session_shared_list': return [{ session: sharedDemo, owner_name: 'Sara' }]
    case 'assistant_session_shared_get':
      if (a.sessionId !== sharedDemo.id) throw 'introuvable'
      return { session: sharedDemo, owner_name: 'Sara', turns: sharedDemoTurns }
    case 'assistant_session_fork': {
      if (a.sessionId !== sharedDemo.id) throw 'introuvable'
      const s: AssistantSession = { ...sharedDemo, id: nid('as'), owner: '', title: `Copie de ${sharedDemo.title}`, mode: 'ask', shared: false, running_task: null, created_at: now(), updated_at: now() }
      assistant.sessions.push(s)
      for (const t of sharedDemoTurns) addTurn(s.id, t.role, t.content, null, false)
      return s
    }
    case 'assistant_session_usage': {
      const turns = assistant.turns[a.sessionId as string] ?? []
      const chars = turns.reduce((n, t) => n + t.content.length, 0)
      return { input_tokens: 1200 * turns.length, output_tokens: 300 * turns.length, cost_usd: turns.length > 0 ? 0.0042 * turns.length : null, context_tokens: Math.ceil(chars / 4) + 9000, context_limit: 32000 }
    }
    case 'assistant_turn_changes': return [{ label: 'Pipeline « Démo » créé', action: 'created', entity_type: 'pipeline' }]
    case 'assistant_turn_undo': {
      const t = (assistant.turns[a.sessionId as string] ?? []).find((x) => x.id === a.turnId)
      if (!t) throw 'introuvable'
      if (t.undone) throw 'ce tour est déjà annulé'
      t.undone = true
      return { undone: ['Pipeline « Démo » créé'], skipped: [] }
    }
    case 'assistant_session_delete': assistant.sessions = assistant.sessions.filter((x) => x.id !== a.sessionId); delete assistant.turns[a.sessionId as string]; return null
    case 'assistant_send': {
      const s = assistant.sessions.find((x) => x.id === a.sessionId)
      if (!s) throw 'introuvable'
      if (s.running_task) throw 'L’Assistant travaille encore sur le message précédent.'
      const t: Task = { id: nid('t'), pipeline_id: null, agent_id: null, title: 'Assistant', external_ref: null, status: 'running', input: { input: a.message }, output: null, error: null, created_at: now(), finished_at: null }
      db.tasks.unshift(t)
      addTurn(s.id, 'user', a.message as string, null)
      if (!s.title) s.title = (a.message as string).slice(0, 60)
      s.running_task = t.id
      void (async () => {
        let out = 'Voici une réponse de démonstration (mode aperçu).'
        let changes = 0
        // En mode « Demander », l'Assistant veut créer un pipeline et attend l'accord ; en « Accepter », il le crée.
        if (s.mode === 'ask') {
          const id = nid('h-as')
          db.human = [...db.human, { id, task_id: t.id, agent_id: 'platform-assistant', kind: 'confirmation', title: 'L’Assistant veut : créer le pipeline « Démo »', detail: '{\n  "name": "Démo"\n}', requested_at: new Date().toISOString() }]
          void bus({ type: 'human', task_id: t.id, agent_id: 'platform-assistant', pending: true })
          const answer = await new Promise<string>((resolve) => approvalWaiters.set(id, resolve))
          if (answer.trim() === 'approve') changes = 1
          else out = 'Action refusée : je n’ai rien modifié.'
        } else if (s.mode === 'auto') changes = 1
        else out = 'Plan : je créerais le pipeline « Démo » avec deux agents. Dites-moi si je peux y aller.'
        // Une construction montre ses actions : l'aperçu du pipeline s'appuie dessus.
        if (changes > 0 && db.pipelines[0]) {
          const name = db.pipelines[0].name
          for (const [tool, args] of [['create_pipeline', { name }], ['add_agent_to_pipeline', { pipeline: name, agent: 'Alice' }]] as const) {
            await sleep(400)
            await bus({ type: 'step', step: step(t.id, 'platform-assistant', 'tool_call', JSON.stringify(args), tool) })
            await sleep(300)
            await bus({ type: 'step', step: step(t.id, 'platform-assistant', 'observation', 'ok', tool) })
          }
        }
        for (const word of out.split(' ')) {
          await sleep(250)
          await bus({ type: 'delta', task_id: t.id, agent_id: 'platform-assistant', text: `${word} ` })
        }
        t.status = 'succeeded'
        t.output = { outputs: { Assistant: out } }
        t.finished_at = now()
        addTurn(s.id, 'assistant', out, t.id)
        const last = assistant.turns[s.id]
        last[last.length - 1].changes = changes
        s.running_task = null
        await bus({ type: 'task_finished', task_id: t.id, status: 'succeeded' })
      })()
      return t
    }
    case 'package_list': return []
    case 'backup_list': return []
    case 'backup_now': return 'C:/sauvegardes/manuelle.db'
    case 'backup_restore': return null
    case 'system_status': return { disk_free_mb: 50000, agents: 3, pipelines: 1, best_backup: null, restore_pending: false }
    case 'package_export': return ['C:/export/pipeline.agentforge.json']
    case 'pipeline_import': return { formats: ['Claude Code'], agents_created: ['Ecrivain', 'Correcteur'], agents_reused: [], skills_created: ['narration'], skills_reused: [], pipelines_created: ['Livre'], warnings: [] }
    case 'pipeline_export': return ['C:/projet/.claude/agents/dev-rust.md', 'C:/projet/.claude/commands/jira-mr.md']
    case 'workspace_file': {
      const svg = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 400 300"><rect width="400" height="300" fill="#9be"/><circle cx="200" cy="150" r="70" fill="#fc3"/><text x="200" y="160" font-size="28" text-anchor="middle" fill="#a40">Lapin</text></svg>'
      return { mime: 'image/svg+xml', size: svg.length, data: btoa(svg) }
    }
    case 'prompt_preview': {
      const ag = a.agent as Agent
      const sample = (a.input as string | null) ?? null
      const unknown: string[] = []
      const values: Record<string, string> = { date: new Date().toISOString().slice(0, 10), heure: new Date().toTimeString().slice(0, 5), agent: ag.name, role: ag.role, modele: ag.model, pipeline: db.pipelines.find((p) => p.id === a.pipelineId)?.name ?? '' }
      const text = ag.system_prompt.replace(/\{\{([^{}]*)\}\}/g, (whole, raw: string) => {
        const k = raw.trim()
        if (k in values) return values[k]
        if (['tache', 'sortie', 'entree'].includes(k)) return sample ?? `‹${k}›`
        if (/^sortie[.:].+/.test(k) && !sample) return `‹${k}›`
        if (!unknown.includes(k)) unknown.push(k)
        return whole
      })
      const skills = db.skills.filter((s) => s.status === 'approved' && (s.agent_id === ag.id || db.assigned[ag.id]?.includes(s.id)))
      const memories = db.memories.filter((m) => m.agent_id === ag.id)
      return {
        sections: [
          { key: 'instructions', title: 'Identité et instructions', text: `Tu es ${ag.name} (${ag.role}).\n${text}` },
          { key: 'rules', title: 'Règles ajoutées par la plateforme', text: '# Autonomie\nTu travailles sans supervision : ne pose pas de question, prends les décisions raisonnables et consigne-les.' },
          ...(memories.length ? [{ key: 'memory', title: 'Mémoire', text: `# Mémoire\nFaits que tu as retenus lors d'exécutions précédentes :\n${memories.map((m) => `- ${m.content}`).join('\n')}` }] : []),
          ...(skills.length ? [{ key: 'skills', title: 'Skills', text: `# Compétences disponibles\n${skills.map((s) => `## ${s.name}\n${s.content}`).join('\n\n')}` }] : []),
        ],
        unknown,
        variables: [],
      }
    }
    case 'agent_test': {
      const ag = a.agent as Agent
      const t: Task = { id: nid('t'), pipeline_id: null, agent_id: ag.id, title: `Essai · ${ag.name}${a.label ? ` (${a.label})` : ''}`, external_ref: null, status: 'running', input: { input: a.input }, output: null, error: null, created_at: now(), finished_at: null }
      db.tasks.unshift(t)
      void (async () => {
        await bus({ type: 'step', step: step(t.id, ag.id, 'input', a.input as string) })
        await sleep(600)
        await bus({ type: 'step', step: step(t.id, ag.id, 'plan', '1. Comprendre la consigne\n2. Rédiger') })
        await sleep(600)
        const out = a.label === 'B' ? 'Il était une fois un lapin très curieux qui aimait les carottes.' : 'Il était une fois un lapin curieux qui aimait les salades.'
        await bus({ type: 'step', step: step(t.id, ag.id, 'usage', JSON.stringify({ provider: ag.provider, model: ag.model, input_tokens: 420, output_tokens: 180, cost_usd: null })) })
        await bus({ type: 'step', step: step(t.id, ag.id, 'final', out) })
        t.status = 'succeeded'
        t.output = { outputs: { [ag.name]: out } }
        t.finished_at = now()
        await bus({ type: 'task_finished', task_id: t.id, status: 'succeeded' })
      })()
      return t
    }
    case 'tool_catalog': return [
      { name: 'fs_read', description: 'Lit un fichier du workspace.' },
      { name: 'fs_write', description: 'Écrit un fichier du workspace.' },
      { name: 'svg_to_png', description: 'Dessine une illustration vectorielle.' },
      { name: 'create_pdf', description: 'Compile un PDF.' },
    ]
    case 'agent_tools_get': return db.agentTools[a.agentId as string] ?? null
    case 'agent_tools_set': { if (a.tools === null) delete db.agentTools[a.agentId as string]; else db.agentTools[a.agentId as string] = a.tools as string[]; return null }
    case 'versions_list': return db.versions.filter((v) => v.entity_type === a.entityType && v.entity_id === a.entityId)
    case 'version_restore': {
      const v = db.versions.find((x) => x.id === a.id)
      if (v?.entity_type !== 'pipeline') return []
      saveVersion('pipeline', v.entity_id, 'avant restauration', pipelineSnapshot(v.entity_id))
      const s = JSON.parse(v.content) as { pipeline: Pipeline; agent_ids: string[]; edges: PipelineEdge[]; agents: { agent: Agent; tools: string[] | null }[] }
      db.pipelines = db.pipelines.map((p) => (p.id === v.entity_id ? s.pipeline : p))
      db.members[v.entity_id] = s.agent_ids.filter((id) => db.agents.some((x) => x.id === id))
      db.edges = [...db.edges.filter((e) => e.pipeline_id !== v.entity_id), ...s.edges]
      for (const sa of s.agents) {
        db.agents = db.agents.map((x) => (x.id === sa.agent.id ? { ...sa.agent, pos_x: x.pos_x, pos_y: x.pos_y } : x))
        if (sa.tools === null) delete db.agentTools[sa.agent.id]
        else db.agentTools[sa.agent.id] = sa.tools
      }
      return s.agent_ids.filter((id) => !db.agents.some((x) => x.id === id)).map((id) => s.agents.find((x) => x.agent.id === id)?.agent.name ?? 'agent supprimé')
    }
    case 'audit_list': return [
      { id: 'au1', created_at: now(), task_id: 't-1', pipeline_id: a.pipelineId ?? 'p-1', agent_id: 'a-dev', agent_name: 'Dev Rust', tool: 'shell_run', detail: '{"command":"cargo test"}', outcome: 'ok', redacted: 0, duration_ms: 4200 },
      { id: 'au2', created_at: now(), task_id: 't-1', pipeline_id: a.pipelineId ?? 'p-1', agent_id: 'a-dev', agent_name: 'Dev Rust', tool: 'fs_read', detail: '{"path":".env"}', outcome: 'ok', redacted: 2, duration_ms: 12 },
      { id: 'au3', created_at: now(), task_id: 't-1', pipeline_id: a.pipelineId ?? 'p-1', agent_id: 'a-dev', agent_name: 'Dev Rust', tool: 'git_push', detail: '{"branch":"main"}', outcome: 'denied', redacted: 0, duration_ms: 15300 },
    ]
    case 'version_rename': db.versions = db.versions.map((v) => (v.id === a.id ? { ...v, label: (a.label as string).trim() } : v)); return null
    case 'version_runs': {
      const out: Record<string, { version_id: string; runs: number; succeeded: number; failed: number }> = {}
      for (const t of db.tasks.filter((x) => x.pipeline_id === a.pipelineId)) {
        const vid = db.taskVersions[t.id]
        if (!vid) continue
        const r = (out[vid] ??= { version_id: vid, runs: 0, succeeded: 0, failed: 0 })
        r.runs++
        if (t.status === 'succeeded') r.succeeded++
        if (t.status === 'failed') r.failed++
      }
      return Object.values(out)
    }
    case 'task_version': { const v = db.versions.find((x) => x.id === db.taskVersions[a.taskId as string]); return v ? { version_id: v.id, number: v.number, label: v.label } : null }
    case 'pipeline_current_snapshot': return pipelineSnapshot(a.pipelineId as string)
    case 'pipeline_snapshot': saveVersion('pipeline', a.pipelineId as string, (a.label as string).trim(), pipelineSnapshot(a.pipelineId as string)); return null
    case 'telemetry_test': {
      const t = db.settings.telemetry as { enabled?: boolean; endpoint?: string } | undefined
      if (!t?.enabled || !t.endpoint) throw new Error('activez l\u2019export et renseignez l\u2019adresse du collecteur')
      return `${t.endpoint.replace(/\/$/, '')}/v1/traces a répondu 200`
    }
    case 'library_get':
    case 'library_sync': {
      if (cmd === 'library_sync') db.library = { url: a.url as string, synced_at: now() }
      const item = (file: string, name: string, description: string, agents: number, skills: number) => ({ file: `C:/bibliotheque/${file}`, path: file, pipelines: [name], description, agents, skills, exported_at: now(), installed: db.pipelines.some((p) => p.name === name) })
      return {
        ...db.library,
        items: db.library.url
          ? [
              item('support/tri-des-tickets.agentforge.json', 'Tri des tickets', 'Classe les tickets entrants, propose une réponse et escalade les cas sensibles.', 3, 1),
              item('veille-concurrentielle.agentforge.json', 'Veille concurrentielle', 'Parcourt le web chaque semaine et rédige une synthèse.', 2, 0),
              item('jira-mr.agentforge.json', 'Jira → MR', 'Du ticket à la merge request, avec revue et tests.', 4, 2),
            ]
          : [],
      }
    }
    case 'library_install': {
      const name = (a.file as string).includes('veille') ? 'Veille concurrentielle' : 'Tri des tickets'
      db.pipelines.push({ id: nid('p'), name, description: '', enabled: true, trigger: { type: 'manual' }, created_at: now() } as Pipeline)
      return { formats: [], agents_created: ['Trieur', 'Rédacteur'], agents_reused: [], skills_created: [], skills_reused: [], pipelines_created: [name], warnings: [] }
    }
    case 'library_publish': return 'jira-mr.agentforge.json'
    case 'pipeline_memory_list': return db.pipelineMemories.filter((x) => x.pipeline_id === a.pipelineId)
    case 'pipeline_memory_add': { const n = { id: nid('pm'), pipeline_id: a.pipelineId as string, content: a.content as string, author: 'Vous', task_id: null as string | null, created_at: now() }; db.pipelineMemories.push(n); return n }
    case 'pipeline_memory_update': { const n = db.pipelineMemories.find((x) => x.id === a.id); if (n) n.content = a.content as string; return null }
    case 'pipeline_memory_delete': db.pipelineMemories = db.pipelineMemories.filter((x) => x.id !== a.id); return null
    case 'pipeline_memory_clear': { const before = db.pipelineMemories.length; db.pipelineMemories = db.pipelineMemories.filter((x) => x.pipeline_id !== a.pipelineId); return before - db.pipelineMemories.length }
    case 'agent_memory_list': return db.memories.filter((m) => m.agent_id === a.agentId)
    case 'agent_memory_add': { const m = { id: nid('m'), agent_id: a.agentId as string, content: a.content as string, created_at: now() }; db.memories.push(m); return m }
    case 'agent_memory_update': { const m = db.memories.find((x) => x.id === a.id); if (m) m.content = a.content as string; return null }
    case 'agent_memory_delete': db.memories = db.memories.filter((x) => x.id !== a.id); return null
    case 'agent_tool_usage': return Object.fromEntries(db.agents.slice(0, 2).map((ag) => [ag.id, { fs_read: 9, fs_write: 2 }]))
    case 'pipeline_usage': return db.pipelines.map((p, i) => ({ pipeline_id: p.id, runs: 6 + i, succeeded: 4, failed: 1, input_tokens: 52000, output_tokens: 18000, cost_usd: 1.2 + i, runs_last_7d: 3, runs_prev_7d: 2, cost_last_7d: 0.8, cost_prev_7d: 0.5 }))
    case 'agent_stats': return db.agents.slice(0, 3).map((ag, i) => ({ agent_id: ag.id, runs: 4 - i, tool_calls: 6 + i, decisions: 3, errors: i, rejections: i === 1 ? 2 : 0, input_tokens: 18400 * (i + 1), output_tokens: 6200, cost_usd: i === 2 ? null : 0.21 * (i + 1), avg_seconds: 12.4 + i * 40 }))
    case 'text_condense': {
      // Simulation : une ligne sur deux, pour montrer un avant / après.
      const lines = (a.text as string).split('\n').filter((l) => l.trim())
      return lines.filter((l, i) => l.startsWith('#') || i % 2 === 0).join('\n')
    }
    case 'eval_judge': return { score: 8, reason: 'Réponse claire et adaptée, une légère imprécision.' }
    case 'agent_connections_get': return db.agentConnections[a.agentId as string] ?? []
    case 'agent_connections_set': db.agentConnections[a.agentId as string] = a.ids as string[]; return null
    case 'connection_test': return (a.connection as { kind: string }).kind === 'github' ? 'Dépôt accessible : acme/site' : 'Dossier accessible : 12 élément(s)'
    case 'agent_options_get': return db.agentOptions[a.agentId as string] ?? { delegates: [], ask_user: false, confirm_tools: [], retries: 0, timeout_secs: 0, light_model: null }
    case 'agent_options_set': db.agentOptions[a.agentId as string] = a.options as AgentOptions; return null
    case 'debug_arm': armed = true; return null
    case 'human_pending': return db.human
    case 'human_answer': approvalWaiters.get(a.id as string)?.(a.answer as string); approvalWaiters.delete(a.id as string); db.human = db.human.filter((h) => h.id !== a.id); void bus({ type: 'human', task_id: 't-1', agent_id: 'a-dev', pending: false }); return true
    case 'sandbox_status': return 'Docker fonctionne : un conteneur de test a tourné.'
    case 'cost_insights': {
      const n = Number(a.days ?? 30)
      const pid = db.pipelines[0]?.id ?? null
      const points = Array.from({ length: Math.min(n, 14) }, (_, i) => new Date(Date.now() - (13 - i) * 86400000).toISOString().slice(0, 10)).flatMap((day, i) =>
        db.agents.slice(0, 3).map((ag, k) => ({ day, pipeline_id: k === 2 && i % 3 === 0 ? null : pid, agent_id: ag.id, input_tokens: 4000 + ((i * 7919 + k * 977) % 20000), output_tokens: 900 + ((i * 3571) % 4000), cost_usd: Number((0.04 + ((i * (k + 2)) % 7) * (k === 1 ? 0.11 : 0.03)).toFixed(2)) })),
      )
      return {
        days: n,
        points,
        outcomes: [
          { pipeline_id: pid, runs: 11, succeeded: 6, failed: 4, cancelled: 1, cost_usd: 6.4, prev_runs: 9, prev_succeeded: 8, prev_failed: 1, prev_cost_usd: 3.1 },
          { pipeline_id: null, runs: 4, succeeded: 4, failed: 0, cancelled: 0, cost_usd: 0.6, prev_runs: 2, prev_succeeded: 2, prev_failed: 0, prev_cost_usd: 0.2 },
        ],
        savings: { cache_tokens: 1_840_000, cache_usd: 5.52, compactions: 7, compaction_tokens: 96_000 },
      }
    }
    case 'daily_stats': {
      const n = Number(a.days ?? 30)
      return Array.from({ length: Math.min(n, 14) }, (_, i) => {
        const d = new Date(Date.now() - (13 - i) * 86400000).toISOString().slice(0, 10)
        return { day: d, succeeded: (i * 3) % 5, failed: i % 4 === 0 ? 1 : 0, cancelled: i % 7 === 0 ? 1 : 0, input_tokens: 9000 + ((i * 7919) % 30000), output_tokens: 2500 + ((i * 3571) % 9000), cost_usd: i % 2 ? 0.12 + i * 0.03 : 0.2 }
      })
    }
    case 'agent_badges': return db.agents.map((ag, i) => ({ agent_id: ag.id, node: db.agentOptions[ag.id]?.node?.kind ?? null, connections: (db.agentConnections[ag.id] ?? []).length, tools: db.agentTools[ag.id]?.length ?? null, skills: i === 1 ? 2 : 0, memories: db.memories.filter((m) => m.agent_id === ag.id).length, delegates: db.agentOptions[ag.id]?.delegates.length ?? 0, confirm_tools: db.agentOptions[ag.id]?.confirm_tools.length ?? 0, ask_user: db.agentOptions[ag.id]?.ask_user ?? false }))
    case 'pipeline_exclusive_agents': return db.agents.slice(0, 2).map((x) => x.name)
    case 'pipeline_delete_full': db.pipelines = db.pipelines.filter((p) => p.id !== a.id); return []
    case 'workspace_usage': return { runs_dir: 'C:/Users/moi/AppData/Roaming/dev.agentforge.app/workspace/runs', total_bytes: 14_200_000, temp_bytes: 86_000, temp_files: 2, runs: [
      { task_id: 't-1', title: 'Ajouter le endpoint /health', status: 'succeeded', bytes: 6_400_000, files: 3, modified: new Date(Date.now() - 9 * 86400000).toISOString(), running: false },
      { task_id: 't-x', title: null, status: null, bytes: 7_800_000, files: 5, modified: new Date(Date.now() - 20 * 86400000).toISOString(), running: false },
    ] }
    case 'workspace_clean': return 6_400_000
    case 'task_delete': db.tasks = db.tasks.filter((t) => t.id !== a.taskId); return null
    case 'mcp_test': return ['mcp__demo__lire', 'mcp__demo__chercher']
    case 'webhook_info': return { port: 4517, has_token: false }
    case 'webhook_token_generate': return 'jeton-de-demonstration-0123456789'
    case 'trigger_status': return null
    case 'trigger_slack_test': return `Le bot lit bien le canal ${a.channel as string}.`
    case 'trigger_email_test': return `Connexion réussie à ${a.host as string} (dossier ${a.folder as string}, dernier message n° 42).`
    case 'task_cancel': return false
    case 'task_resume': return null
    case 'approvals_pending': return db.approvals
    case 'approval_decide': db.approvals = db.approvals.filter((x) => !(x.task_id === a.taskId && x.from_agent_id === a.fromAgentId)); void bus({ type: 'approval', task_id: a.taskId as string, from_agent_id: a.fromAgentId as string, to_agent_id: '', pending: false }); return true
    case 'decisions_recent': return Object.values(db.steps).flat().filter((x) => x.kind === 'decision').slice(-30).reverse()
    case 'task_steps': return db.steps[a.taskId as string] ?? []
    case 'llm_models': return a.provider === 'anthropic' ? ['claude-fable-5-2', 'claude-opus-5-5', 'claude-sonnet-5-5', 'claude-haiku-5-5'] : a.provider === 'openai' ? ['gpt-5', 'gpt-5-mini'] : a.provider === 'gemini' ? ['models/gemini-3.5-flash', 'models/gemini-3.5-flash-lite-preview-06-17', 'models/gemini-3.5-pro-preview-tts', 'models/gemini-3.8-flash-native-audio-thinking-dialog'] : ['qwen2.5-coder', 'llama3.1']
    case 'task_messages': return db.messages[a.taskId as string] ?? []
    case 'dashboard_stats': {
      const ok = db.tasks.filter((t) => t.status === 'succeeded').length
      const ko = db.tasks.filter((t) => t.status === 'failed').length
      return { agents_total: db.agents.length, pipelines_total: db.pipelines.length, pipelines_enabled: db.pipelines.filter((p) => p.enabled).length,
        tasks_total: db.tasks.length, tasks_active: db.tasks.filter((t) => t.status === 'running' || t.status === 'pending').length,
        tasks_succeeded: ok, tasks_failed: ko, success_rate: ok + ko ? ok / (ok + ko) : null,
        skills_learned: db.skills.filter((s) => s.origin === 'learned' && s.status === 'approved').length,
        skills_pending: db.skills.filter((s) => s.origin === 'learned' && s.status === 'pending').length }
    }

    case 'kb_list': return db.kbs
    case 'kb_list_for_agent': return db.kbs.filter((k) => k.owner_id === a.agentId || (db.kbAgents[k.id] ?? []).includes(a.agentId as string))
    case 'kb_agents_all': return db.kbAgents
    case 'kb_agents_set': db.kbAgents[a.kbId as string] = a.agentIds as string[]; return null
    case 'kb_create': { const k: KnowledgeBase = { id: nid('kb'), name: a.name as string, scope: a.scope as KnowledgeBase['scope'], owner_id: a.ownerId as string | null, source: a.source, embedding_model: a.embeddingSpec as string, dimension: 256, created_at: now() }; db.kbs.push(k); return k }
    case 'kb_index': return simulateIndex(a.onProgress as Channel<IndexProgress> | undefined)
    case 'kb_index_cancel': return null
    case 'kb_stats_all': return Object.fromEntries(db.kbs.map((k) => [k.id, [12, 87]]))
    case 'app_export': return { dir: `${a.dest as string}\\${(a.name as string).toLowerCase().replace(/[^a-z0-9]+/g, '-')}`, agents: (a.agentIds as string[]).length, knowledge_bases: 1, files: 12, chunks: 87, port: a.port as number, requirements: ['Variable d\'environnement ANTHROPIC_API_KEY (clé Anthropic)', 'Ollama en marche, avec le modèle d\'embedding « nomic-embed-text »'], widget_key: 'k'.repeat(64), widget_origins: (a.widget as { origins: string[] }).origins, script_snippet: `<script src="http://localhost:${a.port as number}/widget.js" data-key="${'k'.repeat(64)}" defer></script>`, iframe_snippet: `<iframe src="http://localhost:${a.port as number}/embed#k=${'k'.repeat(64)}" title="Assistant"></iframe>` }
    case 'app_export_start': return null
    case 'kb_open_source': return null
    case 'chat_files': return ['docs/deploiement.md', 'docs/securite.md', 'src/auth/jwt.rs']
    case 'kb_update': { const k = db.kbs.find((x) => x.id === a.kbId); if (k) { k.name = a.name as string; k.source = a.source; k.embedding_model = a.embeddingSpec as string } return k }
    case 'kb_delete': db.kbs = db.kbs.filter((k) => k.id !== a.kbId); return null
    case 'chat_send': return simulateChat(a.question as string, a.onEvent as Channel<ChatEvent>)
    case 'chat_cancel': return true
    case 'pipeline_export_data': {
      const p = db.pipelines.find((x) => x.id === a.pipelineId)
      if (!p) throw 'pipeline not found'
      return { format: 'agentforge-pipeline', version: 1, exported_at: new Date().toISOString(), pipelines: [{ pipeline: p, agents: [], edges: [], settings: {}, memory: [] }], agents: [], skills: [] }
    }
    case 'activity_list': return mockActivity.slice(0, (a.limit as number) ?? 100)
    case 'task_started_by': return 'Sara'
    case 'kb_conv_list': return kbConvs.filter((c) => c.agent_id === a.agentId).map((c) => ({ ...c, data: '' })).sort((x, y) => y.updated_at.localeCompare(x.updated_at))
    case 'kb_conv_get': { const c = kbConvs.find((x) => x.id === a.id); if (!c) throw 'introuvable'; return c }
    case 'kb_conv_save': {
      const prev = kbConvs.find((x) => x.id === a.id)
      const c = { id: prev?.id ?? nid('kc'), owner: '', agent_id: a.agentId as string, title: a.title as string, shared: prev?.shared ?? false, data: JSON.stringify(a.data), created_at: prev?.created_at ?? now(), updated_at: now() }
      if (prev) Object.assign(prev, c)
      else kbConvs.push(c)
      return c
    }
    case 'kb_conv_delete': { const i = kbConvs.findIndex((x) => x.id === a.id); if (i >= 0) kbConvs.splice(i, 1); return null }
    case 'kb_conv_share': { const c = kbConvs.find((x) => x.id === a.id); if (!c) throw 'introuvable'; c.shared = a.shared as boolean; return c }
    case 'kb_conv_shared_list': return [kbConvShared(a.agentId as string)]
    case 'kb_conv_shared_get': { if (a.id !== 'kc-partagee') throw 'introuvable'; return kbConvShared('') }
    case 'kb_conv_fork': { const s = kbConvShared(''); const c = { ...s.conversation, id: nid('kc'), owner: '', shared: false, title: `Copie de ${s.conversation.title}` }; kbConvs.push(c); return c }
    case 'kb_conv_import_legacy': return 0

    case 'settings_get': return db.settings[a.key as string] ?? null
    case 'settings_set': db.settings[a.key as string] = a.value; return null
    case 'secret_set': db.secrets.add(a.key as string); return null
    case 'secret_exists': return db.secrets.has(a.key as string)
    case 'secret_delete': db.secrets.delete(a.key as string); return null
    case 'connector_test':
      return a.kind === 'jira' ? 'Connecté en tant que Bot Acme (simulation)'
        : a.kind === 'github' ? 'Dépôt accessible : acme/site (simulation)'
        : a.kind === 'confluence' ? 'Connecté : 3 espace(s) visible(s) (simulation)'
        : 'Projet accessible : acme/api (simulation)'
    default: throw new Error(`mock: commande non gérée « ${cmd} »`)
  }
}

export function installMock() {
  mockIPC(
    (cmd, payload) => {
      // L'interface passe par le répartiteur commun : `rpc` (et `rpc_stream` pour les commandes en flux).
      const p = payload as { cmd?: string; args?: Args; onEvent?: unknown } | undefined
      if (cmd === 'rpc' && p?.cmd) return handle(p.cmd, p.args)
      if (cmd === 'rpc_stream' && p?.cmd) return handle(p.cmd, { ...p.args, onEvent: p.onEvent, onProgress: p.onEvent })
      return handle(cmd, payload as Args | undefined)
    },
    { shouldMockEvents: true },
  )
}
