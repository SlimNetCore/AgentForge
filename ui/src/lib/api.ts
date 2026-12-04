// Appels IPC typés vers le backend Tauri. Les noms d'arguments sont en camelCase
// (conversion automatique vers les paramètres snake_case des commandes Rust).
import { Channel, invoke } from '@tauri-apps/api/core'

import type {
  Agent,
  ChatEvent,
  DashboardStats,
  EdgeKind,
  ExportFile,
  ImportReport,
  PendingApproval,
  Version,
  ExportTarget,
  HistoryMessage,
  IndexReport,
  KbSource,
  KnowledgeBase,
  KnowledgeScope,
  AgentMessage,
  AgentMemory,
  AgentStat,
  AgentStep,
  LlmProvider,
  Pipeline,
  PipelineDetail,
  PipelineEdge,
  Skill,
  SkillStatus,
  Task,
} from './types'

export const api = {
  // Agents
  agentList: () => invoke<Agent[]>('agent_list'),
  agentCreate: (agent: Agent) => invoke<Agent>('agent_create', { agent }),
  agentUpdate: (agent: Agent) => invoke<Agent>('agent_update', { agent }),
  agentDelete: (id: string) => invoke<void>('agent_delete', { id }),

  // Skills
  skillList: () => invoke<Skill[]>('skill_list'),
  skillListForAgent: (agentId: string) => invoke<Skill[]>('skill_list_for_agent', { agentId }),
  skillCreate: (skill: Skill) => invoke<Skill>('skill_create', { skill }),
  skillUpdate: (id: string, content: string) => invoke<Skill>('skill_update', { id, content }),
  skillDelete: (id: string) => invoke<void>('skill_delete', { id }),
  skillSetStatus: (id: string, status: SkillStatus) => invoke<void>('skill_set_status', { id, status }),
  skillAssign: (agentId: string, skillId: string) => invoke<void>('skill_assign', { agentId, skillId }),
  skillUnassign: (agentId: string, skillId: string) => invoke<void>('skill_unassign', { agentId, skillId }),

  // Pipelines
  pipelineList: () => invoke<Pipeline[]>('pipeline_list'),
  pipelineDetail: (id: string) => invoke<PipelineDetail>('pipeline_detail', { id }),
  pipelineCreate: (name: string, description: string, trigger: unknown = {}) =>
    invoke<Pipeline>('pipeline_create', { name, description, trigger }),
  pipelineUpdate: (pipeline: Pipeline) => invoke<Pipeline>('pipeline_update', { pipeline }),
  pipelineDelete: (id: string) => invoke<void>('pipeline_delete', { id }),
  pipelineAgentAdd: (pipelineId: string, agentId: string) =>
    invoke<void>('pipeline_agent_add', { pipelineId, agentId }),
  pipelineAgentRemove: (pipelineId: string, agentId: string) =>
    invoke<void>('pipeline_agent_remove', { pipelineId, agentId }),
  edgeAdd: (pipelineId: string, fromAgentId: string, toAgentId: string, kind: EdgeKind, maxIterations: number, condition: string | null = null) =>
    invoke<PipelineEdge>('edge_add', { pipelineId, fromAgentId, toAgentId, kind, maxIterations, condition }),
  edgeDelete: (id: string) => invoke<void>('edge_delete', { id }),
  pipelineRun: (pipelineId: string, title: string, input: string) =>
    invoke<Task>('pipeline_run', { pipelineId, title, input }),

  pipelineExportPreview: (pipelineIds: string[], target: ExportTarget) =>
    invoke<ExportFile[]>('pipeline_export_preview', { pipelineIds, target }),
  pipelineImport: (dir: string) => invoke<ImportReport>('pipeline_import', { dir }),
  pipelineExport: (pipelineIds: string[], target: ExportTarget, dest: string) =>
    invoke<string[]>('pipeline_export', { pipelineIds, target, dest }),

  // Tâches & dashboard
  taskList: (limit = 100) => invoke<Task[]>('task_list', { limit }),
  workspaceFile: (path: string, taskId?: string) => invoke<{ mime: string; data: string; size: number }>('workspace_file', { path, taskId: taskId ?? null }),
  agentTest: (agent: Agent, input: string, label: string | null) => invoke<Task>('agent_test', { agent, input, label }),
  toolCatalog: () => invoke<{ name: string; description: string }[]>('tool_catalog'),
  agentToolsGet: (agentId: string) => invoke<string[] | null>('agent_tools_get', { agentId }),
  agentToolsSet: (agentId: string, tools: string[] | null) => invoke<void>('agent_tools_set', { agentId, tools }),
  versionsList: (entityType: string, entityId: string) => invoke<Version[]>('versions_list', { entityType, entityId }),
  versionRestore: (id: string) => invoke<void>('version_restore', { id }),
  pipelineSnapshot: (pipelineId: string, label: string) => invoke<void>('pipeline_snapshot', { pipelineId, label }),
  agentMemoryList: (agentId: string) => invoke<AgentMemory[]>('agent_memory_list', { agentId }),
  agentMemoryAdd: (agentId: string, content: string) => invoke<AgentMemory>('agent_memory_add', { agentId, content }),
  agentMemoryUpdate: (id: string, content: string) => invoke<void>('agent_memory_update', { id, content }),
  agentMemoryDelete: (id: string) => invoke<void>('agent_memory_delete', { id }),
  agentStats: () => invoke<AgentStat[]>('agent_stats'),
  evalJudge: (provider: LlmProvider, model: string, input: string, output: string, criteria: string) =>
    invoke<{ score: number; reason: string }>('eval_judge', { provider, model, input, output, criteria }),
  mcpTest: (server: { name: string; command: string; args: string[]; env: Record<string, string> }) => invoke<string[]>('mcp_test', { server }),
  webhookInfo: () => invoke<{ port: number; has_token: boolean }>('webhook_info'),
  webhookTokenGenerate: () => invoke<string>('webhook_token_generate'),
  taskCancel: (taskId: string) => invoke<boolean>('task_cancel', { taskId }),
  taskResume: (taskId: string, fromAgentId?: string) => invoke<void>('task_resume', { taskId, fromAgentId: fromAgentId ?? null }),
  approvalsPending: () => invoke<PendingApproval[]>('approvals_pending'),
  approvalDecide: (taskId: string, fromAgentId: string, approve: boolean, edited: string | null, feedback: string | null) =>
    invoke<boolean>('approval_decide', { taskId, fromAgentId, approve, edited, feedback }),
  decisionsRecent: (limit = 30) => invoke<AgentStep[]>('decisions_recent', { limit }),
  taskSteps: (taskId: string) => invoke<AgentStep[]>('task_steps', { taskId }),
  taskMessages: (taskId: string) => invoke<AgentMessage[]>('task_messages', { taskId }),
  dashboardStats: () => invoke<DashboardStats>('dashboard_stats'),

  // Connaissance & chat
  kbList: () => invoke<KnowledgeBase[]>('kb_list'),
  kbListForAgent: (agentId: string) => invoke<KnowledgeBase[]>('kb_list_for_agent', { agentId }),
  kbCreate: (p: {
    name: string
    scope: KnowledgeScope
    ownerId: string | null
    source: KbSource
    embeddingSpec: string
  }) => invoke<KnowledgeBase>('kb_create', p),
  kbIndex: (kbId: string) => invoke<IndexReport>('kb_index', { kbId }),
  kbDelete: (kbId: string) => invoke<void>('kb_delete', { kbId }),
  /** Streame les événements sur `onEvent` ; renvoie la réponse complète. */
  chatSend: (agentId: string, history: HistoryMessage[], question: string, onEvent: (e: ChatEvent) => void) => {
    const channel = new Channel<ChatEvent>()
    channel.onmessage = onEvent
    return invoke<string>('chat_send', { agentId, history, question, onEvent: channel })
  },

  // Paramètres, secrets, connecteurs
  settingsGet: <T = unknown>(key: string) => invoke<T | null>('settings_get', { key }),
  settingsSet: (key: string, value: unknown) => invoke<void>('settings_set', { key, value }),
  /** Teste l'accès au fournisseur (clé valide / serveur joignable) et renvoie ses modèles. */
  llmModels: (provider: LlmProvider) => invoke<string[]>('llm_models', { provider }),
  connectorTest: (kind: 'jira' | 'gitlab') => invoke<string>('connector_test', { kind }),
  secretSet: (key: string, value: string) => invoke<void>('secret_set', { key, value }),
  secretExists: (key: string) => invoke<boolean>('secret_exists', { key }),
  secretDelete: (key: string) => invoke<void>('secret_delete', { key }),
}

/** Message d'erreur lisible (le backend sérialise ses erreurs en simple chaîne). */
export function errorMessage(e: unknown): string {
  return typeof e === 'string' ? e : e instanceof Error ? e.message : JSON.stringify(e)
}
