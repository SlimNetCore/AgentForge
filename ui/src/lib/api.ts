// Appels typés vers le moteur (application de bureau ou serveur d'équipe, voir `transport.ts`). Les noms d'arguments sont en camelCase
// (conversion automatique vers les paramètres snake_case des commandes Rust).
import type { ActivityEntry } from '@/components/team/activity'
import type { InvitationInfo } from '@/components/team/invite'
import { isTeam } from '@/stores/session'
import { call as invoke, stream } from './transport'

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
  IndexProgress,
  IndexReport,
  KbSource,
  KnowledgeBase,
  KnowledgeScope,
  AgentMessage,
  AgentMemory,
  AgentBadges,
  DailyStat,
  AgentOptions,
  HumanRequest,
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

/** Paquet proposé par la bibliothèque partagée. */
export interface LibraryItem {
  file: string
  path: string
  pipelines: string[]
  description: string
  agents: number
  skills: number
  exported_at: string
  /** Un pipeline de même nom existe déjà ici. */
  installed: boolean
}

export interface LibraryState {
  url: string
  synced_at: string | null
  items: LibraryItem[]
}

/** Note de la mémoire partagée d'un pipeline. */
export interface PipelineMemory {
  id: string
  pipeline_id: string
  content: string
  /** Nom de l'agent auteur, ou « Vous ». */
  author: string
  task_id: string | null
  created_at: string
}

/** Action d'un agent consignée dans le journal d'audit. */
export interface AuditEntry {
  id: string
  created_at: string
  task_id: string
  pipeline_id: string | null
  agent_id: string
  agent_name: string
  tool: string
  detail: string
  outcome: 'ok' | 'error' | 'denied'
  redacted: number
  duration_ms: number
}

/** Exécutions d'une version de pipeline. */
export interface VersionRuns {
  version_id: string
  runs: number
  succeeded: number
  failed: number
}

/** Version du pipeline utilisée par une exécution (`label` vide si elle n'est pas nommée). */
export interface TaskVersion {
  version_id: string
  number: number
  label: string
}

export interface CostInsights {
  days: number
  points: { day: string; pipeline_id: string | null; agent_id: string; input_tokens: number; output_tokens: number; cost_usd: number | null }[]
  outcomes: {
    pipeline_id: string | null
    runs: number
    succeeded: number
    failed: number
    cancelled: number
    cost_usd: number | null
    prev_runs: number
    prev_succeeded: number
    prev_failed: number
    prev_cost_usd: number | null
  }[]
  savings: { cache_tokens: number; cache_usd: number | null; compactions: number; compaction_tokens: number }
}

export interface PromptPreview {
  sections: { key: 'instructions' | 'rules' | 'memory' | 'skills'; title: string; text: string }[]
  /** Variables écrites dans les instructions mais non remplacées. */
  unknown: string[]
  variables: { name: string; description: string }[]
}

/** Conversation du chat de connaissance ; `data` est le JSON `{ msgs }` (vide dans les listes). */
export interface KbConversation {
  id: string
  owner: string
  agent_id: string
  title: string
  shared: boolean
  data: string
  created_at: string
  updated_at: string
}

/** Conversation du chat de connaissance partagée par un collègue, en lecture. */
export interface SharedKbConversation {
  conversation: KbConversation
  owner_name: string
}

/** Réglages d'une question posée à la base de connaissance. */
export interface ChatOptions {
  files?: string[]
  wide?: boolean
  /** Bases interrogées (vide : toutes celles de l'agent). */
  kbs?: string[]
  /** Re-classement des extraits par le modèle. */
  rerank?: boolean
  /** Identifiant pour pouvoir arrêter la réponse (`chatCancel`). */
  requestId?: string
}

/** Conversation d'un collègue, partagée en lecture. */
export interface SharedSession {
  session: AssistantSession
  owner_name: string
}

/** Conversation partagée, ouverte en lecture seule : ses tours (sans le détail des changements). */
export interface SharedSessionView extends SharedSession {
  turns: AssistantTurn[]
}

/** Conversation avec l'Assistant. */
export interface AssistantSession {
  id: string
  owner: string
  title: string
  provider: LlmProvider
  model: string
  /** `ask` : demander avant chaque modification ; `auto` : agir seul ; `plan` : lire seulement. */
  mode: 'ask' | 'auto' | 'plan'
  /** Partagée en lecture avec l'équipe. */
  shared: boolean
  /** Tâche du tour en cours, s'il y en a un. */
  running_task: string | null
  created_at: string
  updated_at: string
}

export interface AssistantTurn {
  id: string
  session_id: string
  seq: number
  role: 'user' | 'assistant'
  content: string
  task_id: string | null
  error: boolean
  /** Les changements de ce tour ont été annulés. */
  undone: boolean
  /** Nombre d'éléments que ce tour a créés ou modifiés. */
  changes: number
  created_at: string
}

/** Consommation d'une conversation et remplissage de son contexte. */
export interface SessionUsage {
  input_tokens: number
  output_tokens: number
  /** Absent quand aucun tarif n'est réglé pour les modèles utilisés. */
  cost_usd: number | null
  context_tokens: number
  context_limit: number
}

/** Un changement fait par un tour de l'Assistant. */
export interface AssistantChange {
  label: string
  action: 'created' | 'modified'
  entity_type: string
}

/** Résultat d'un retour en arrière : annulé, et laissé (avec la raison). */
export interface UndoReport {
  undone: string[]
  skipped: string[]
}

/** Membre d'un espace d'équipe. */
export interface TeamMember {
  id: string
  email: string
  name: string
  role: string
  disabled: boolean
  created_at: string
}

/** Groupe de membres, avec les identifiants de ses membres. */
export interface TeamGroup {
  id: string
  name: string
  members: string[]
}

/** À qui un pipeline restreint est ouvert : un membre ou un groupe. */
export interface AccessSubject {
  type: 'user' | 'group'
  id: string
}

export const api = {
  pipelineExportData: (pipelineId: string) => invoke<unknown>('pipeline_export_data', { pipelineId }),
  invitationCreate: (role: string, hours: number) => invoke<{ id: string; token: string; role: string; expires_at: string }>('invitation_create', { role, hours }),
  invitationList: () => invoke<InvitationInfo[]>('invitation_list'),
  invitationRevoke: (id: string) => invoke<void>('invitation_revoke', { id }),
  groupList: () => invoke<TeamGroup[]>('group_list'),
  groupCreate: (name: string) => invoke<TeamGroup>('group_create', { name }),
  groupDelete: (id: string) => invoke<void>('group_delete', { id }),
  groupSetMembers: (id: string, userIds: string[]) => invoke<void>('group_set_members', { id, userIds }),
  pipelineAccessGet: (pipelineId: string) => invoke<AccessSubject[]>('pipeline_access_get', { pipelineId }),
  pipelineAccessSet: (pipelineId: string, subjects: AccessSubject[]) => invoke<void>('pipeline_access_set', { pipelineId, subjects }),
  userList: () => invoke<TeamMember[]>('user_list'),
  userCreate: (email: string, name: string, role: string, password: string) => invoke<TeamMember>('user_create', { email, name, role, password }),
  userUpdate: (id: string, name: string, role: string, disabled: boolean) => invoke<TeamMember>('user_update', { id, name, role, disabled }),
  userResetPassword: (id: string, password: string) => invoke<void>('user_reset_password', { id, password }),
  meChangePassword: (current: string, next: string) => invoke<void>('me_change_password', { current, new: next }),
  // Agents
  agentList: () => invoke<Agent[]>('agent_list'),
  agentCreate: (agent: Agent) => invoke<Agent>('agent_create', { agent }),
  agentGet: (id: string) => invoke<Agent>('agent_get', { id }),
  agentUpdate: (agent: Agent) => invoke<Agent>('agent_update', { agent }),
  /** Déplace l'agent sur le canevas sans modifier son contenu (ni sa version). */
  agentMove: (id: string, posX: number, posY: number) => invoke<void>('agent_move', { id, posX, posY }),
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
  packagePreview: (pipelineIds: string[], includeEnv: boolean) => invoke<string>('package_preview', { pipelineIds, includeEnv }),
  packageExport: (pipelineIds: string[], includeEnv: boolean, dest: string) => invoke<string[]>('package_export', { pipelineIds, includeEnv, dest }),
  packageList: (dir: string) => invoke<{ file: string; pipelines: string[]; agents: number; skills: number; exported_at: string }[]>('package_list', { dir }),
  backupList: () => invoke<{ file: string; size: number; modified: string; agents: number; pipelines: number }[]>('backup_list'),
  backupNow: () => invoke<string>('backup_now'),
  backupRestore: (file: string) => invoke<void>('backup_restore', { file }),
  systemStatus: () =>
    invoke<{ disk_free_mb: number | null; agents: number; pipelines: number; best_backup: { file: string; size: number; modified: string; agents: number; pipelines: number } | null; restore_pending: boolean }>('system_status'),
  pipelineImport: (dir: string) => invoke<ImportReport>('pipeline_import', { dir }),
  pipelineExport: (pipelineIds: string[], target: ExportTarget, dest: string) =>
    invoke<string[]>('pipeline_export', { pipelineIds, target, dest }),

  // Tâches & dashboard
  taskList: (limit = 100) => invoke<Task[]>('task_list', { limit }),
  workspaceFile: (path: string, taskId?: string) => invoke<{ mime: string; data: string; size: number }>('workspace_file', { path, taskId: taskId ?? null }),
  assistantSessionList: () => invoke<AssistantSession[]>('assistant_session_list'),
  assistantSessionGet: (sessionId: string) => invoke<{ session: AssistantSession; turns: AssistantTurn[] }>('assistant_session_get', { sessionId }),
  /** Sans `mode`, le serveur choisit : « Demander » en équipe, « Accepter » en local. */
  assistantSessionCreate: (provider: LlmProvider, model: string, mode?: AssistantSession['mode']) => invoke<AssistantSession>('assistant_session_create', { provider, model, mode: mode ?? null }),
  assistantSessionUpdate: (sessionId: string, patch: { title?: string; provider?: LlmProvider; model?: string; mode?: AssistantSession['mode'] }) =>
    invoke<AssistantSession>('assistant_session_update', { sessionId, title: patch.title ?? null, provider: patch.provider ?? null, model: patch.model ?? null, mode: patch.mode ?? null }),
  assistantTurnChanges: (sessionId: string, turnId: string) => invoke<AssistantChange[]>('assistant_turn_changes', { sessionId, turnId }),
  assistantTurnUndo: (sessionId: string, turnId: string) => invoke<UndoReport>('assistant_turn_undo', { sessionId, turnId }),
  assistantSessionDelete: (sessionId: string) => invoke<null>('assistant_session_delete', { sessionId }),
  assistantSessionImport: (provider: LlmProvider, model: string, title: string, turns: { role: string; content: string; error: boolean }[]) =>
    invoke<AssistantSession>('assistant_session_import', { provider, model, title, turns }),
  assistantSend: (sessionId: string, message: string, mentions?: { kind: string; id: string }[]) =>
    invoke<Task>('assistant_send', { sessionId, message, mentions: mentions && mentions.length > 0 ? mentions : null }),
  assistantSessionShare: (sessionId: string, shared: boolean) => invoke<AssistantSession>('assistant_session_share', { sessionId, shared }),
  assistantSessionSharedList: () => invoke<SharedSession[]>('assistant_session_shared_list'),
  assistantSessionSharedGet: (sessionId: string) => invoke<SharedSessionView>('assistant_session_shared_get', { sessionId }),
  /** Reprend à son compte une conversation partagée : copie du texte, mode « Demander ». */
  assistantSessionFork: (sessionId: string) => invoke<AssistantSession>('assistant_session_fork', { sessionId }),
  assistantSessionUsage: (sessionId: string) => invoke<SessionUsage>('assistant_session_usage', { sessionId }),
  agentTest: (agent: Agent, input: string, label: string | null) => invoke<Task>('agent_test', { agent, input, label }),
  /** Prompt système tel qu'il serait envoyé pour cet agent (brouillon compris), découpé par origine. */
  promptPreview: (agent: Agent, pipelineId: string | null, input: string | null) => invoke<PromptPreview>('prompt_preview', { agent, pipelineId, input }),
  toolCatalog: (agentId?: string) => invoke<{ name: string; description: string }[]>('tool_catalog', { agentId: agentId ?? null }),
  agentConnectionsGet: (agentId: string) => invoke<string[]>('agent_connections_get', { agentId }),
  agentConnectionsSet: (agentId: string, ids: string[]) => invoke<void>('agent_connections_set', { agentId, ids }),
  connectionTest: (connection: unknown) => invoke<string>('connection_test', { connection }),
  agentToolsGet: (agentId: string) => invoke<string[] | null>('agent_tools_get', { agentId }),
  agentToolsSet: (agentId: string, tools: string[] | null) => invoke<void>('agent_tools_set', { agentId, tools }),
  versionsList: (entityType: string, entityId: string) => invoke<Version[]>('versions_list', { entityType, entityId }),
  /** Renvoie les agents de la version qui n'existent plus (pipelines). */
  versionRestore: (id: string) => invoke<string[]>('version_restore', { id }),
  auditList: (pipelineId: string | null, limit = 500) => invoke<AuditEntry[]>('audit_list', { pipelineId, limit }),
  versionRename: (id: string, label: string) => invoke<void>('version_rename', { id, label }),
  versionRuns: (pipelineId: string) => invoke<VersionRuns[]>('version_runs', { pipelineId }),
  taskVersion: (taskId: string) => invoke<TaskVersion | null>('task_version', { taskId }),
  pipelineCurrentSnapshot: (pipelineId: string) => invoke<string>('pipeline_current_snapshot', { pipelineId }),
  pipelineSnapshot: (pipelineId: string, label: string) => invoke<void>('pipeline_snapshot', { pipelineId, label }),
  telemetryTest: () => invoke<string>('telemetry_test'),
  libraryGet: () => invoke<LibraryState>('library_get'),
  librarySync: (url: string) => invoke<LibraryState>('library_sync', { url }),
  libraryInstall: (file: string) => invoke<ImportReport>('library_install', { file }),
  libraryPublish: (pipelineId: string, message: string) => invoke<string>('library_publish', { pipelineId, message }),
  pipelineMemoryList: (pipelineId: string) => invoke<PipelineMemory[]>('pipeline_memory_list', { pipelineId }),
  pipelineMemoryAdd: (pipelineId: string, content: string) => invoke<PipelineMemory>('pipeline_memory_add', { pipelineId, content }),
  pipelineMemoryUpdate: (id: string, content: string) => invoke<void>('pipeline_memory_update', { id, content }),
  pipelineMemoryDelete: (id: string) => invoke<void>('pipeline_memory_delete', { id }),
  pipelineMemoryClear: (pipelineId: string) => invoke<number>('pipeline_memory_clear', { pipelineId }),
  agentMemoryList: (agentId: string) => invoke<AgentMemory[]>('agent_memory_list', { agentId }),
  agentMemoryAdd: (agentId: string, content: string) => invoke<AgentMemory>('agent_memory_add', { agentId, content }),
  agentMemoryUpdate: (id: string, content: string) => invoke<void>('agent_memory_update', { id, content }),
  agentMemoryDelete: (id: string) => invoke<void>('agent_memory_delete', { id }),
  pipelineUsage: () =>
    invoke<
      {
        pipeline_id: string
        runs: number
        succeeded: number
        failed: number
        input_tokens: number
        output_tokens: number
        cost_usd: number | null
        runs_last_7d: number
        runs_prev_7d: number
        cost_last_7d: number | null
        cost_prev_7d: number | null
      }[]
    >('pipeline_usage'),
  agentStats: () => invoke<AgentStat[]>('agent_stats'),
  /** Par agent : nombre d'appels de chaque outil dans l'historique. */
  agentToolUsage: () => invoke<Record<string, Record<string, number>>>('agent_tool_usage'),
  evalJudge: (provider: LlmProvider, model: string, input: string, output: string, criteria: string) =>
    invoke<{ score: number; reason: string }>('eval_judge', { provider, model, input, output, criteria }),
  /** Version plus courte d'un skill ou d'instructions, proposée par un modèle ; rien n'est enregistré. */
  textCondense: (provider: LlmProvider, model: string, kind: 'skill' | 'prompt', text: string) => invoke<string>('text_condense', { provider, model, kind, text }),
  agentOptionsGet: (agentId: string) => invoke<AgentOptions>('agent_options_get', { agentId }),
  agentOptionsSet: (agentId: string, options: AgentOptions) => invoke<void>('agent_options_set', { agentId, options }),
  humanPending: () => invoke<HumanRequest[]>('human_pending'),
  /** Débogueur : la prochaine exécution de ce pipeline démarre en pas à pas. */
  debugArm: (pipelineId: string) => invoke<void>('debug_arm', { pipelineId }),
  humanAnswer: (id: string, answer: string) => invoke<boolean>('human_answer', { id, answer }),
  sandboxStatus: () => invoke<string>('sandbox_status'),
  dailyStats: (days: number) => invoke<DailyStat[]>('daily_stats', { days }),
  /** Coûts par jour, pipeline et agent, résultats par pipeline et économies (cache, compaction). */
  costInsights: (days: number) => invoke<CostInsights>('cost_insights', { days }),
  agentBadges: () => invoke<AgentBadges[]>('agent_badges'),
  pipelineExclusiveAgents: (id: string) => invoke<string[]>('pipeline_exclusive_agents', { id }),
  pipelineDeleteFull: (id: string, withAgents: boolean) => invoke<string[]>('pipeline_delete_full', { id, withAgents }),
  workspaceUsage: () => invoke<import('@/components/settings/FilesCard').WorkspaceUsage>('workspace_usage'),
  workspaceClean: (taskIds: string[], temp: boolean) => invoke<number>('workspace_clean', { request: { task_ids: taskIds, temp } }),
  taskDelete: (taskId: string) => invoke<void>('task_delete', { taskId }),
  mcpTest: (server: { name: string; command: string; args: string[]; env: Record<string, string> }) => invoke<string[]>('mcp_test', { server }),
  webhookInfo: () => invoke<{ port: number; has_token: boolean }>('webhook_info'),
  webhookTokenGenerate: () => invoke<string>('webhook_token_generate'),
  triggerStatus: (pipelineId: string) => invoke<{ at: string; error: string } | null>('trigger_status', { pipelineId }),
  triggerSlackTest: (channel: string) => invoke<string>('trigger_slack_test', { channel }),
  triggerEmailTest: (args: { pipelineId: string; host: string; port: number; user: string; folder: string; password: string | null }) => invoke<string>('trigger_email_test', args),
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
  backgroundStatus: () => invoke<boolean>('background_status'),
  backgroundSet: (enabled: boolean) => invoke<void>('background_set', { enabled }),
  kbOpenSource: (kbId: string, path: string, reveal = false) => invoke<void>('kb_open_source', { kbId, path, reveal }),
  kbUpdate: (p: { kbId: string; name: string; source: KbSource; embeddingSpec: string }) => invoke<KnowledgeBase>('kb_update', p),
  /** Indexe la base ; `onProgress` reçoit l'avancement (fichiers traités, débit). */
  kbIndex: (kbId: string, onProgress?: (p: IndexProgress) => void) => {
    return stream<IndexReport, IndexProgress>('kb_index', { kbId }, (p) => onProgress?.(p))
  },
  kbIndexCancel: (kbId: string) => invoke<void>('kb_index_cancel', { kbId }),
  /** Par base : [fichiers, extraits] indexés. */
  kbStatsAll: () => invoke<Record<string, [number, number]>>('kb_stats_all'),
  appExport: (p: { name: string; description: string; agentIds: string[]; dest: string; port: number; widget: { origins: string[]; title: string; accent: string } }) => invoke<AppExport>('app_export', p),
  appExportStart: (dir: string) => invoke<void>('app_export_start', { dir }),
  kbDelete: (kbId: string) => invoke<void>('kb_delete', { kbId }),
  kbAgentsAll: () => invoke<Record<string, string[]>>('kb_agents_all'),
  kbAgentsSet: (kbId: string, agentIds: string[]) => invoke<void>('kb_agents_set', { kbId, agentIds }),
  /** Streame les événements sur `onEvent` ; renvoie la réponse complète. */
  chatSend: (agentId: string, history: HistoryMessage[], question: string, onEvent: (e: ChatEvent) => void, o: ChatOptions = {}) => {
    return stream<string, ChatEvent>('chat_send', { agentId, history, question, files: o.files ?? [], wide: o.wide ?? false, kbs: o.kbs ?? [], rerank: o.rerank ?? false, requestId: o.requestId }, onEvent)
  },
  /** Arrête une réponse en cours (seul son demandeur le peut) ; `false` si elle est déjà finie. */
  chatCancel: (requestId: string) => invoke<boolean>('chat_cancel', { requestId }),
  /** Fil d'activité de l'équipe (récent d'abord) ; `before` : identifiant de la dernière ligne déjà reçue. */
  activityList: (limit: number, before?: string) => invoke<ActivityEntry[]>('activity_list', { limit, before: before ?? null }),
  /** Nom du membre qui a lancé l'exécution (`null` : déclencheur ou clé d'API). */
  taskStartedBy: (taskId: string) => invoke<string | null>('task_started_by', { taskId }),
  kbConvList: (agentId: string) => invoke<KbConversation[]>('kb_conv_list', { agentId }),
  kbConvGet: (id: string) => invoke<KbConversation>('kb_conv_get', { id }),
  kbConvSave: (agentId: string, id: string | null, title: string, data: unknown) => invoke<KbConversation>('kb_conv_save', { agentId, id, title, data }),
  kbConvDelete: (id: string) => invoke<void>('kb_conv_delete', { id }),
  kbConvShare: (id: string, shared: boolean) => invoke<KbConversation>('kb_conv_share', { id, shared }),
  kbConvSharedList: (agentId: string) => invoke<SharedKbConversation[]>('kb_conv_shared_list', { agentId }),
  kbConvSharedGet: (id: string) => invoke<SharedKbConversation>('kb_conv_shared_get', { id }),
  kbConvFork: (id: string) => invoke<KbConversation>('kb_conv_fork', { id }),
  /** Application locale : reprend l'ancien historique (une fois) ; renvoie le nombre de conversations reprises. */
  kbConvImportLegacy: (agentId: string) => invoke<number>('kb_conv_import_legacy', { agentId }),
  /** Fichiers indexés interrogeables par l'agent (filtre du chat). */
  chatFiles: (agentId: string) => invoke<string[]>('chat_files', { agentId }),

  // Paramètres, secrets, connecteurs
  settingsGet: <T = unknown>(key: string) => invoke<T | null>('settings_get', { key }),
  settingsSet: (key: string, value: unknown) => invoke<void>('settings_set', { key, value }),
  /** Teste l'accès au fournisseur (clé valide / serveur joignable) et renvoie ses modèles. */
  // En équipe, le serveur n'a pas de CLI à interroger pour « Claude Code » : liste fixe (l'appel est relayé à l'application du membre).
  llmModels: (provider: LlmProvider) => (provider === 'claude_code' && isTeam() ? Promise.resolve(['claude-sonnet-5-5', 'claude-opus-5-5', 'claude-haiku-5-5', 'sonnet', 'opus']) : invoke<string[]>('llm_models', { provider })),
  connectorTest: (kind: 'jira' | 'gitlab' | 'github' | 'confluence') => invoke<string>('connector_test', { kind }),
  secretSet: (key: string, value: string) => invoke<void>('secret_set', { key, value }),
  secretExists: (key: string) => invoke<boolean>('secret_exists', { key }),
  secretDelete: (key: string) => invoke<void>('secret_delete', { key }),
}

/** Message d'erreur lisible (le backend sérialise ses erreurs en simple chaîne). */
export function errorMessage(e: unknown): string {
  return typeof e === 'string' ? e : e instanceof Error ? e.message : JSON.stringify(e)
}

/** Résultat d'un export en application autonome. */
export interface AppExport {
  dir: string
  agents: number
  knowledge_bases: number
  files: number
  chunks: number
  port: number
  requirements: string[]
  /** Clé publique du widget : n'ouvre que le chat. */
  widget_key: string
  widget_origins: string[]
  /** Balise `<script>` (bulle de chat) à coller dans une application existante. */
  script_snippet: string
  /** Iframe équivalente. */
  iframe_snippet: string
}
