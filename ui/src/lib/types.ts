// Types générés par ts-rs (bindings/) + types propres à l'IHM.
export type { Agent } from '@/bindings/Agent'
export type { AgentStep } from '@/bindings/AgentStep'
export type { AgentMemory } from '@/bindings/AgentMemory'
export type { AgentStat } from '@/bindings/AgentStat'
export type { AgentBadges } from '@/bindings/AgentBadges'
export type { DailyStat } from '@/bindings/DailyStat'
export type { AgentOptions } from '@/bindings/AgentOptions'
export type { NodeConfig } from '@/bindings/NodeConfig'
export type { HumanRequest } from '@/bindings/HumanRequest'
export type { AgentMessage } from '@/bindings/AgentMessage'
export type { BusEvent } from '@/bindings/BusEvent'
export type { ChatEvent } from '@/bindings/ChatEvent'
export type { Citation } from '@/bindings/Citation'
export type { DashboardStats } from '@/bindings/DashboardStats'
export type { EdgeKind } from '@/bindings/EdgeKind'
export type { IndexReport } from '@/bindings/IndexReport'
export type { IndexProgress } from '@/bindings/IndexProgress'
export type { KnowledgeBase } from '@/bindings/KnowledgeBase'
export type { KnowledgeScope } from '@/bindings/KnowledgeScope'
export type { LlmProvider } from '@/bindings/LlmProvider'
export type { MessageKind } from '@/bindings/MessageKind'
export type { PendingApproval } from '@/bindings/PendingApproval'
export type { Pipeline } from '@/bindings/Pipeline'
export type { PipelineEdge } from '@/bindings/PipelineEdge'
export type { Skill } from '@/bindings/Skill'
export type { SkillStatus } from '@/bindings/SkillStatus'
export type { Task } from '@/bindings/Task'
export type { Version } from '@/bindings/Version'
export type { TaskStatus } from '@/bindings/TaskStatus'

import type { Pipeline } from '@/bindings/Pipeline'
import type { PipelineEdge } from '@/bindings/PipelineEdge'

export interface PipelineDetail {
  pipeline: Pipeline
  agent_ids: string[]
  edges: PipelineEdge[]
}

/** Source d'une base de connaissance (miroir de `forge_rag::KbSource`). */
export type KbSource =
  | { type: 'folder'; path: string }
  | { type: 'git'; path: string }
  | { type: 'confluence'; base_url: string; email: string; space_key: string }

/** Message d'historique envoyé au backend (miroir de `forge_core::llm::ChatMessage`). */
export interface HistoryMessage {
  role: 'user' | 'assistant'
  content: string
}

export type ExportTarget = 'claude' | 'copilot' | 'opencode'
export interface ExportFile {
  path: string
  content: string
}

export interface ImportReport {
  formats: string[]
  agents_created: string[]
  agents_reused: string[]
  skills_created: string[]
  skills_reused: string[]
  pipelines_created: string[]
  warnings: string[]
}
