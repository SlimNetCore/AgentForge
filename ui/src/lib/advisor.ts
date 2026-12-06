/** Analyse d'un pipeline : conseils pour consommer moins de jetons, s'exécuter plus vite, et serveurs MCP utiles à chaque agent. */

import type { Agent, AgentOptions, AgentStat, PipelineEdge, Skill } from './types'

export type AdviceCategory = 'tokens' | 'speed' | 'mcp'
export type AdviceLevel = 'high' | 'medium' | 'low'

/** Serveur MCP tel qu'il est enregistré dans les paramètres. */
export interface McpServer {
  name: string
  command: string
  args: string[]
  env: Record<string, string>
}

/** Changement que la plateforme peut appliquer elle-même. */
export type AdviceAction =
  | { type: 'remove_edge'; edgeId: string; label: string }
  | { type: 'set_review_iterations'; edge: PipelineEdge; value: number; label: string }
  | { type: 'set_timeout'; agentId: string; seconds: number; label: string }
  | { type: 'set_mcp'; agentId: string; servers: string[]; label: string }
  /** `others` : les autres agents du pipeline, qui doivent garder leurs serveurs actuels. */
  | { type: 'add_mcp'; agentIds: string[]; others: string[]; server: McpServer; label: string }
  | { type: 'parallelize'; edge: PipelineEdge; sources: string[]; label: string }
  | { type: 'set_iterations'; agentIds: string[]; value: number; label: string }
  | { type: 'remove_agent'; agentId: string; label: string }
  | { type: 'set_tools'; agentId: string; tools: string[]; label: string }
  | { type: 'reject_skills'; skills: { id: string; name: string }[]; label: string }
  | { type: 'set_model'; agentId: string; model: string; label: string }
  | { type: 'set_light_model'; agentId: string; model: string; label: string }
  | { type: 'batch'; actions: AdviceAction[]; summary: string; label: string }

/** Texte dont la plateforme peut proposer une version plus courte, à valider avant enregistrement. */
export interface RewriteTarget {
  kind: 'skill' | 'prompt'
  /** Identifiant du skill, ou de l'agent pour ses instructions. */
  id: string
  name: string
  /** Agent dont le modèle rédige la proposition. */
  agentId: string
  tokens: number
}

export interface Advice {
  id: string
  category: AdviceCategory
  level: AdviceLevel
  agentId?: string
  title: string
  detail: string
  /** Conseils de même nature, fusionnés en un seul quand ils touchent plusieurs agents. */
  group?: 'tools' | 'iterations'
  /** Gain attendu, en clair. */
  gain?: string
  action?: AdviceAction
  /** Textes à raccourcir : la proposition est rédigée par un modèle, puis validée par l'utilisateur. */
  rewrite?: RewriteTarget[]
}

export interface AdvisorInput {
  /** Agents du pipeline. */
  agents: Agent[]
  edges: PipelineEdge[]
  skills: Record<string, Skill[]>
  /** Textes déjà raccourcis ou jugés denses (clé `skill:<id>` ou `prompt:<id>` → empreinte du texte). */
  condensed?: Record<string, string>
  /** Outils autorisés par agent ; `null` = tous. */
  toolPolicy: Record<string, string[] | null>
  /** Nombre d'outils réellement présentés à l'agent. */
  toolCount: Record<string, number>
  /** Noms des outils présentés à l'agent. */
  toolNames: Record<string, string[]>
  /** Par agent : nombre d'appels de chaque outil dans l'historique des exécutions. */
  toolUsage: Record<string, Record<string, number>>
  /** Connexions de l'agent, dont ses serveurs MCP (`mcp:<nom>`, `mcp:-` = aucun, aucune entrée = tous). */
  connections: Record<string, string[]>
  options: Record<string, AgentOptions>
  stats: AgentStat[]
  mcpServers: McpServer[]
  /** Modèles disponibles par fournisseur ; liste vide si le fournisseur n'a pas répondu. */
  models: Record<string, string[]>
}

export interface AdvisorReport {
  advice: Advice[]
  /** Jetons envoyés à chaque appel du modèle avant même la tâche, tous agents confondus (estimation). */
  fixedTokens: number
  /** Chaîne d'agents la plus longue, dans l'ordre : elle fixe la durée minimale d'une exécution. */
  criticalPath: string[]
  /** Durée observée de cette chaîne, en secondes ; `null` sans historique. */
  criticalSeconds: number | null
}

const MCP = 'mcp:'
const MCP_NONE = 'mcp:-'
/** Estimation courante : un jeton pour quatre caractères. */
export const tokensOf = (text: string): number => Math.round(text.length / 4)

/** Réglage où sont notés les textes déjà raccourcis, ou jugés déjà denses. */
export const CONDENSED_KEY = 'advisor:condensed'
export const condensedKey = (kind: 'skill' | 'prompt', id: string) => `${kind}:${id}`

/** Empreinte d'un texte : dès qu'il change, il peut de nouveau être proposé au raccourcissement. */
export function textSignature(text: string): string {
  let h = 5381
  for (let i = 0; i < text.length; i++) h = ((h << 5) + h + text.charCodeAt(i)) | 0
  return `${text.length}:${h >>> 0}`
}
/** Coût approximatif de la définition d'un outil, envoyée à chaque appel du modèle. */
export const TOOL_TOKENS = 150
/** Limite d'étapes proposée : assez haute pour un agent qui écrit du code, assez basse pour borner un dérapage. */
const STEP_LIMIT = 40
const nf = (n: number) => Math.round(n).toLocaleString('fr-FR')
const fold = (s: string) =>
  s
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()

/** Serveurs MCP connus, avec les indices qui les rendent utiles à un agent. */
export const MCP_CATALOG: { server: McpServer; purpose: string; needs: string; keywords: RegExp; aliases: RegExp }[] = [
  {
    server: { name: 'context7', command: 'npx', args: ['-y', '@upstash/context7-mcp'], env: {} },
    purpose: 'documentation à jour des bibliothèques et frameworks, pour éviter les API inventées ou périmées',
    needs: 'Node.js',
    keywords: /documentation|bibliotheque|library|librairie|\bdocs?\b|sdk|dependance|research|recherche doc/,
    aliases: /context7/,
  },
  {
    server: { name: 'git', command: 'uvx', args: ['mcp-server-git'], env: {} },
    purpose: 'historique, diff et état du dépôt : indispensable à un relecteur qui doit voir ce qui a changé',
    needs: 'uv (uvx)',
    keywords: /\bdiff\b|commit|branche|branch|merge|pull request|\bpr\b|revue de code|code review|review|relecteur|reviewer|historique git|\bgit\b/,
    aliases: /\bgit\b|git-|-git/,
  },
  {
    server: { name: 'playwright', command: 'npx', args: ['-y', '@playwright/mcp@latest'], env: {} },
    purpose: 'pilotage d’un navigateur : vérifier une interface, reproduire un parcours, tests de bout en bout',
    needs: 'Node.js',
    keywords: /frontend|front-end|navigateur|browser|e2e|bout en bout|end-to-end|page web/,
    aliases: /playwright|browser|puppeteer/,
  },
  {
    server: { name: 'sequential-thinking', command: 'npx', args: ['-y', '@modelcontextprotocol/server-sequential-thinking'], env: {} },
    purpose: 'raisonnement par étapes pour les décisions de conception et la planification',
    needs: 'Node.js',
    keywords: /architect|strategi|planner|designer/,
    aliases: /sequential|thinking/,
  },
]

/** Outils de lecture gardés d'office : sans eux un agent ne peut même plus consulter son contexte. */
const BASIC_TOOLS = /^(fs_read|fs_list|fs_search|knowledge_search)$/

/**
 * Liste d'outils proposée à un agent, d'après son historique : ceux qu'il a réellement appelés, les outils de
 * lecture de base, et ceux des serveurs MCP qui lui sont attribués ou conseillés. `null` sans historique :
 * rien ne permet alors de dire lesquels lui servent.
 */
function usedTools(a: Agent, input: AdvisorInput): string[] | null {
  const usage = input.toolUsage[a.id] ?? {}
  if (Object.keys(usage).length === 0) return null
  const mine = (input.connections[a.id] ?? []).filter((c) => c.startsWith(MCP) && c !== MCP_NONE).map((c) => c.slice(MCP.length))
  const text = profile(a)
  const wanted = MCP_CATALOG.filter((e) => e.keywords.test(text)).map((e) => e.aliases)
  // Même nettoyage que le nom d'outil côté serveur : `mcp__<serveur>__<outil>`.
  const serverOf = (tool: string) => /^mcp__(.+?)__/.exec(tool)?.[1] ?? null
  const keep = (input.toolNames[a.id] ?? []).filter((t) => {
    if (usage[t] || BASIC_TOOLS.test(t)) return true
    const server = serverOf(t)
    if (!server) return false
    return mine.some((m) => m.replace(/[^A-Za-z0-9_-]/g, '_') === server) || wanted.some((w) => w.test(server.toLowerCase()))
  })
  return keep.length > 0 && keep.length < (input.toolNames[a.id] ?? []).length ? keep : null
}

/**
 * Sans historique : liste déduite du rôle et des textes de l'agent. Les outils de lecture, ceux que ses
 * instructions ou ses skills citent, l'écriture pour qui produit, et les familles (git, tickets, PR, web,
 * tests) dont son profil parle. Moins sûr que l'usage réel.
 */
function guessedTools(a: Agent, input: AdvisorInput): string[] | null {
  const names = input.toolNames[a.id] ?? []
  const skills = input.skills[a.id] ?? []
  const text = fold(`${a.name} ${a.role} ${a.system_prompt} ${skills.map((s) => s.content).join(' ')}`)
  const mine = (input.connections[a.id] ?? []).filter((c) => c.startsWith(MCP) && c !== MCP_NONE).map((c) => c.slice(MCP.length))
  const wanted = MCP_CATALOG.filter((e) => e.keywords.test(profile(a))).map((e) => e.aliases)
  const families: [RegExp, RegExp][] = [
    [/^git_/, /\bgit\b|commit|branche|branch/],
    [/^issue_/, /ticket|issue|jira/],
    [/^(pr_|repo_)/, /pull request|merge request|\bpr\b|\bmr\b/],
    [/^web_/, /\bweb\b|internet|recherche en ligne|documentation/],
    [/^run_tests$/, /test/],
    [/^source_/, /source|document/],
    [/^(generate_image|svg_to_png)$/, /image|illustration|svg/],
    [/^create_pdf$/, /pdf/],
  ]
  const keep = names.filter((t) => {
    if (BASIC_TOOLS.test(t) || text.includes(t.toLowerCase())) return true
    const server = /^mcp__(.+?)__/.exec(t)?.[1]
    if (server) return mine.some((m) => m.replace(/[^A-Za-z0-9_-]/g, '_') === server) || wanted.some((w) => w.test(server.toLowerCase()))
    if (t === 'fs_write') return !looksReviewer(a)
    return families.some(([tool, hint]) => tool.test(t) && hint.test(text))
  })
  return keep.length > 0 && keep.length < names.length ? keep : null
}

/** Modèle plus léger du même fournisseur, s'il figure dans la liste des modèles disponibles. */
function lighterModel(model: string, available: string[]): string | null {
  const m = model.toLowerCase()
  const swaps: [RegExp, string][] = [
    [/opus|fable|mythos/, 'sonnet'],
    [/gpt-5(?!.*(mini|nano))/, 'mini'],
    [/^o3(?!-mini)/, 'mini'],
  ]
  for (const [heavy, light] of swaps) {
    if (!heavy.test(m)) continue
    // D'abord le même identifiant, famille remplacée (même génération), sinon le plus récent de la famille légère.
    const twin = light === 'sonnet' ? m.replace(heavy, light) : `${m}-${light}`
    const found = available.find((x) => x.toLowerCase() === twin)
    if (found) return found
    const family = available.filter((x) => x.toLowerCase().includes(light) && (light === 'sonnet' || x.toLowerCase().startsWith(m.split('-').slice(0, 2).join('-'))))
    return family.sort().pop() ?? null
  }
  return null
}

const looksReviewer = (a: Agent) => /review|relect|relir|correct|audit|valid|critique|\bqa\b/.test(fold(`${a.name} ${a.role}`))

/** Ce que fait l'agent, pour y chercher des indices : son nom, son rôle et le début de ses instructions (la suite cite trop de sujets annexes). */
const profile = (a: Agent) => fold(`${a.name} ${a.role} ${a.system_prompt.slice(0, 400)}`)

/** Analyse le pipeline. Fonction pure : toutes les données sont dans `input`. */
export function analyzePipeline(input: AdvisorInput): AdvisorReport {
  const { agents, edges } = input
  const advice: Advice[] = []
  const byId = new Map(agents.map((a) => [a.id, a]))
  const name = (id: string) => byId.get(id)?.name ?? '?'
  const stat = new Map(input.stats.map((s) => [s.agent_id, s]))
  const flow = edges.filter((e) => byId.has(e.from_agent_id) && byId.has(e.to_agent_id))
  const forward = flow.filter((e) => !['review', 'loop', 'dialogue'].includes(e.kind))
  const out = (id: string) => forward.filter((e) => e.from_agent_id === id)
  const inc = (id: string) => forward.filter((e) => e.to_agent_id === id)

  // ------------------------------------------------------------ jetons
  let fixedTokens = 0
  for (const a of agents) {
    const skills = input.skills[a.id] ?? []
    const prompt = tokensOf(a.system_prompt)
    const skillTokens = skills.reduce((n, s) => n + tokensOf(s.content), 0)
    const tools = (input.toolCount[a.id] ?? 0) * TOOL_TOKENS
    const fixed = prompt + skillTokens + tools
    fixedTokens += fixed

    const settled = (kind: 'skill' | 'prompt', id: string, text: string) => input.condensed?.[condensedKey(kind, id)] === textSignature(text)
    const heavy = skills.filter((s) => tokensOf(s.content) >= 400)
    const shortenable = heavy.filter((s) => !settled('skill', s.id, s.content))
    // Si tous les skills lourds ont déjà été raccourcis ou jugés denses, il n'y a plus rien à proposer ici.
    if (skillTokens > 3000 && (heavy.length === 0 || shortenable.length > 0)) {
      const biggest = [...skills].sort((x, y) => y.content.length - x.content.length).slice(0, 3)
      advice.push({
        id: `skills-${a.id}`,
        category: 'tokens',
        level: skillTokens > 6000 ? 'high' : 'medium',
        agentId: a.id,
        title: `${a.name} : ${skills.length} skill${skills.length > 1 ? 's' : ''}, environ ${nf(skillTokens)} jetons à chaque appel`,
        detail: `Tous les skills attribués sont recopiés en entier dans les instructions, à chaque appel du modèle. Les plus lourds : ${biggest.map((s) => `${s.name} (${nf(tokensOf(s.content))})`).join(', ')}. La plateforme peut rédiger une version plus courte de chacun, sans retirer de règle : vous comparez l’avant et l’après, puis vous validez.`,
        gain: `souvent 30 à 50 % de ${nf(skillTokens)} jetons par appel, pour tous les agents qui utilisent ces skills`,
        rewrite: [...shortenable].sort((x, y) => y.content.length - x.content.length).map((s) => ({ kind: 'skill' as const, id: s.id, name: s.name, agentId: a.id, tokens: tokensOf(s.content) })),
      })
    }
    const learned = skills.filter((s) => s.origin === 'learned')
    if (learned.length >= 4) {
      advice.push({
        id: `learned-${a.id}`,
        category: 'tokens',
        level: 'medium',
        agentId: a.id,
        title: `${a.name} : ${learned.length} skills appris s’accumulent`,
        detail: `Chaque exécution peut ajouter un skill appris, et tous restent envoyés à chaque appel (environ ${nf(learned.reduce((n, s) => n + tokensOf(s.content), 0))} jetons). Plusieurs décrivent souvent la même leçon : gardez le meilleur, fusionnez ou rejetez les autres dans l’onglet Skills.`,
        gain: 'moins de jetons et des consignes moins contradictoires',
        action: {
          type: 'reject_skills',
          // Les deux leçons les plus récentes sont gardées ; les autres restent dans l'onglet Skills, à réapprouver au besoin.
          skills: [...learned].sort((x, y) => y.created_at.localeCompare(x.created_at)).slice(2).map((s) => ({ id: s.id, name: s.name })),
          label: 'Garder les 2 plus récents',
        },
      })
    }
    if (prompt > 2500 && !settled('prompt', a.id, a.system_prompt)) {
      advice.push({
        id: `prompt-${a.id}`,
        category: 'tokens',
        level: prompt > 5000 ? 'high' : 'medium',
        agentId: a.id,
        title: `${a.name} : instructions longues (environ ${nf(prompt)} jetons)`,
        detail: 'Les instructions sont renvoyées à chaque appel du modèle, donc multipliées par le nombre d’étapes de l’agent. Gardez le rôle, les règles et le format de sortie ; déplacez les procédures détaillées dans un skill attribué seulement aux agents qui en ont besoin.',
        gain: 'quelques centaines à quelques milliers de jetons par appel',
        rewrite: [{ kind: 'prompt', id: a.id, name: `Instructions de ${a.name}`, agentId: a.id, tokens: prompt }],
      })
    }
    const policy = input.toolPolicy[a.id]
    const count = input.toolCount[a.id] ?? 0
    if (policy == null && count > 12) {
      const used = usedTools(a, input)
      const kept = used ?? guessedTools(a, input)
      advice.push({
        id: `tools-${a.id}`,
        group: 'tools',
        category: 'tokens',
        level: count > 25 ? 'high' : 'medium',
        agentId: a.id,
        title: `${a.name} : ${count} outils présentés, aucun filtre`,
        detail: `La définition de chaque outil est envoyée à chaque appel (environ ${nf(count * TOOL_TOKENS)} jetons ici). ${used ? `D’après l’historique, il n’en a appelé que ${Object.keys(input.toolUsage[a.id] ?? {}).length} : la plateforme peut le limiter à ceux-là, aux outils de lecture de base et à ceux de ses serveurs MCP.` : kept ? 'Il n’a pas encore d’historique d’appels : la liste proposée est déduite de son rôle, de ses instructions et de ses skills (lecture, outils cités, écriture s’il produit, serveurs MCP de son rôle). Elle est moins sûre qu’une liste fondée sur l’usage : relisez-la à la validation.' : 'Il n’a pas d’historique d’appels et son rôle ne permet pas d’écarter d’outil : réglez la liste dans son onglet Outils.'}`,
        gain: `environ ${nf(Math.max(0, count - (kept?.length ?? 8)) * TOOL_TOKENS)} jetons par appel en gardant ${kept?.length ?? 8} outils`,
        action: kept ? { type: 'set_tools', agentId: a.id, tools: kept, label: used ? `Garder ${kept.length} outils` : `Garder ${kept.length} outils (d’après le rôle)` } : undefined,
      })
    }
    if (a.max_iterations > STEP_LIMIT) {
      advice.push({
        id: `iterations-${a.id}`,
        group: 'iterations',
        category: 'tokens',
        level: 'low',
        agentId: a.id,
        title: `${a.name} : jusqu’à ${nf(a.max_iterations)} étapes autorisées`,
        detail: `Un agent qui tourne en rond consomme jusqu’à cette limite, et chaque étape renvoie tout l’historique de l’échange. ${STEP_LIMIT} étapes suffisent à la plupart des rôles et bornent le coût d’un dérapage.`,
        action: { type: 'set_iterations', agentIds: [a.id], value: STEP_LIMIT, label: `Limiter à ${STEP_LIMIT} étapes` },
      })
    }
    if (/opus|fable|mythos|gpt-5(?!.*(mini|nano))|o3(?!-mini)/.test(a.model.toLowerCase()) && /relect|review|correct|resum|traduc/.test(fold(a.name))) {
      const lighter = lighterModel(a.model, input.models[a.provider] ?? [])
      advice.push({
        id: `model-${a.id}`,
        category: 'tokens',
        level: 'medium',
        agentId: a.id,
        title: `${a.name} : modèle haut de gamme pour une tâche de relecture ou de mise en forme`,
        detail: `Il utilise « ${a.model} ». Relire, corriger, résumer ou classer se fait très bien avec un modèle plus léger du même fournisseur, plusieurs fois moins cher et plus rapide. ${lighter ? `Proposition : « ${lighter} ».` : 'La liste des modèles du fournisseur n’a pas pu être lue : choisissez-le dans la fiche de l’agent.'} Le banc d’essai de l’agent permet de comparer les deux.`,
        gain: 'coût et durée de cet agent divisés par plusieurs',
        action: lighter ? { type: 'set_model', agentId: a.id, model: lighter, label: `Passer à ${lighter}` } : undefined,
      })
    }
    const s = stat.get(a.id)
    if (s && s.runs >= 2 && /opus|fable|mythos|gpt-5(?!.*(mini|nano))|o3(?!-mini)/.test(a.model.toLowerCase()) && !advice.some((x) => x.id === `model-${a.id}`) && s.tool_calls / s.runs <= 4) {
      const lighter = lighterModel(a.model, input.models[a.provider] ?? [])
      if (lighter) {
        advice.push({
          id: `model-${a.id}`,
          category: 'tokens',
          level: 'high',
          agentId: a.id,
          title: `${a.name} : modèle haut de gamme pour un travail léger`,
          detail: `Il utilise « ${a.model} » mais n’appelle en moyenne que ${nf(s.tool_calls / s.runs)} outil(s) par passage (${s.runs} passages) : son travail se résume surtout à rédiger. Un modèle plus léger du même fournisseur est plusieurs fois moins cher et plus rapide. Proposition : « ${lighter} ». Le banc d’essai de l’agent permet de comparer les deux avant de décider.`,
          gain: 'coût et durée de cet agent divisés par plusieurs',
          action: { type: 'set_model', agentId: a.id, model: lighter, label: `Passer à ${lighter}` },
        })
      }
    }
    // Modèle haut de gamme avec beaucoup d'outils : le travail reste sur le grand modèle, mais le plan et les
    // résumés d'historique (appels courts, sans outils) peuvent passer par un modèle léger.
    if (s && s.runs >= 2 && !input.options[a.id]?.light_model && !advice.some((x) => x.id === `model-${a.id}`) && /opus|fable|mythos|gpt-5(?!.*(mini|nano))|o3(?!-mini)/.test(a.model.toLowerCase()) && s.tool_calls / s.runs > 4) {
      const lighter = lighterModel(a.model, input.models[a.provider] ?? [])
      if (lighter) {
        advice.push({
          id: `light-${a.id}`,
          category: 'tokens',
          level: 'medium',
          agentId: a.id,
          title: `${a.name} : modèle léger possible pour le plan et les résumés`,
          detail: `Il travaille avec « ${a.model} » (${nf(s.tool_calls / s.runs)} appels d’outil par passage). Le travail doit rester sur ce modèle, mais le plan initial et les résumés qui compactent un long historique sont des appels courts sans outils : « ${lighter} » les fait pour une fraction du prix.`,
          gain: 'les appels de plan et de résumé coûtent plusieurs fois moins',
          action: { type: 'set_light_model', agentId: a.id, model: lighter, label: `Utiliser ${lighter}` },
        })
      }
    }
    if (s && s.runs > 0) {
      // Sans boucle de revue dans le schéma actuel, ces rejets appartiennent au passé : rien à corriger.
      if (s.rejections >= 2 && s.rejections >= s.runs / 2 && edges.some((e) => e.kind === 'review' && e.from_agent_id === a.id)) {
        advice.push({
          id: `rejected-${a.id}`,
          category: 'tokens',
          level: 'high',
          agentId: a.id,
          title: `${a.name} : travail rejeté ${s.rejections} fois sur ${s.runs} passages`,
          detail: 'Chaque rejet relance l’agent et son relecteur. Lisez les motifs dans l’historique des exécutions : s’ils se répètent, ajoutez le critère manquant aux instructions de l’agent, ou vérifiez que le relecteur juge bien ce que cet agent est censé produire.',
          gain: 'jusqu’à deux tiers des jetons de la boucle de revue',
        })
      }
      if (s.errors >= 3 && s.errors >= s.tool_calls / 4) {
        advice.push({
          id: `errors-${a.id}`,
          category: 'tokens',
          level: 'medium',
          agentId: a.id,
          title: `${a.name} : ${s.errors} appels d’outil en échec sur ${s.tool_calls}`,
          detail: 'Un appel raté coûte un aller-retour complet avec le modèle. Regardez quels outils échouent (chemin inexistant, droit manquant, connecteur non configuré) et corrigez la cause, ou retirez l’outil de cet agent.',
        })
      }
    }
  }

  // Agent qui pèse le plus dans l'historique.
  const totalIn = agents.reduce((n, a) => n + (stat.get(a.id)?.input_tokens ?? 0), 0)
  if (totalIn > 0 && agents.length >= 3) {
    const top = [...agents].sort((x, y) => (stat.get(y.id)?.input_tokens ?? 0) - (stat.get(x.id)?.input_tokens ?? 0))[0]
    const share = (stat.get(top.id)?.input_tokens ?? 0) / totalIn
    if (share >= 0.35) {
      advice.push({
        id: `top-${top.id}`,
        category: 'tokens',
        level: 'medium',
        agentId: top.id,
        title: `${top.name} consomme ${Math.round(share * 100)} % des jetons du pipeline`,
        detail: `D’après l’historique : ${nf(stat.get(top.id)?.input_tokens ?? 0)} jetons en entrée sur ${nf(totalIn)}. C’est l’agent où une optimisation rapporte le plus : commencez par ses skills, ses outils et la taille de ce qu’il reçoit des agents précédents.`,
      })
    }
  }

  for (const e of flow.filter((x) => x.kind === 'review' && x.max_iterations > 3)) {
    advice.push({
      id: `review-${e.id}`,
      category: 'tokens',
      level: 'medium',
      agentId: e.from_agent_id,
      title: `Revue ${name(e.from_agent_id)} ↔ ${name(e.to_agent_id)} : jusqu’à ${e.max_iterations} allers-retours`,
      detail: 'Chaque aller-retour renvoie le travail complet au relecteur, puis le travail et les retours à l’auteur. Au-delà de 3, un désaccord tient en général à une consigne ambiguë, pas à un manque d’essais.',
      gain: `jusqu’à ${e.max_iterations - 3} allers-retours évités`,
      action: { type: 'set_review_iterations', edge: e, value: 3, label: 'Limiter à 3' },
    })
  }

  for (const a of agents) {
    const sources = inc(a.id)
    if (sources.length >= 4) {
      advice.push({
        id: `fanin-${a.id}`,
        category: 'tokens',
        level: 'medium',
        agentId: a.id,
        title: `${a.name} reçoit le travail de ${sources.length} agents`,
        detail: `Les résultats de ${sources.map((e) => name(e.from_agent_id)).join(', ')} lui sont tous transmis en entier. Supprimez les liens dont il n’a pas besoin, ou demandez aux agents en amont de terminer par un résumé court destiné au suivant.`,
        gain: 'une entrée plus courte à chaque passage',
      })
    }
  }

  // ------------------------------------------------------------ vitesse
  // Ordre topologique (les liens de revue ne comptent pas).
  // Un relecteur travaille dans le passage de l'auteur qu'il relit : il n'est pas un maillon à part.
  const reviews = flow.filter((e) => e.kind === 'review')
  const onlyReviewer = (id: string) => reviews.some((e) => e.to_agent_id === id) && out(id).length === 0 && inc(id).length === 0
  const order: string[] = []
  const degree = new Map(agents.map((a) => [a.id, inc(a.id).length]))
  const queue = agents.filter((a) => degree.get(a.id) === 0 && !onlyReviewer(a.id)).map((a) => a.id)
  while (queue.length > 0) {
    const id = queue.shift() as string
    order.push(id)
    for (const e of out(id)) {
      const d = (degree.get(e.to_agent_id) ?? 1) - 1
      degree.set(e.to_agent_id, d)
      if (d === 0) queue.push(e.to_agent_id)
    }
  }
  const seconds = (id: string) => stat.get(id)?.avg_seconds ?? 0
  const hasTimes = agents.some((a) => seconds(a.id) > 0)
  // Chemin le plus long : en durée observée si elle existe, sinon en nombre d'agents.
  const best = new Map<string, { cost: number; prev: string | null }>()
  for (const id of order) {
    const reviewers = reviews.filter((e) => e.from_agent_id === id).map((e) => e.to_agent_id)
    const own = hasTimes ? seconds(id) + reviewers.reduce((n, r) => n + seconds(r), 0) : 1
    let top: { cost: number; prev: string | null } = { cost: own, prev: null }
    for (const e of inc(id)) {
      const before = best.get(e.from_agent_id)
      if (before && before.cost + own > top.cost) top = { cost: before.cost + own, prev: e.from_agent_id }
    }
    best.set(id, top)
  }
  let end: string | null = null
  for (const [id, v] of best) if (end === null || v.cost > (best.get(end)?.cost ?? 0)) end = id
  const criticalPath: string[] = []
  for (let cur = end; cur; cur = best.get(cur)?.prev ?? null) criticalPath.unshift(cur)
  const criticalSeconds = hasTimes && end ? (best.get(end)?.cost ?? 0) : null

  if (criticalPath.length >= 5) {
    advice.push({
      id: 'critical-path',
      category: 'speed',
      level: criticalPath.length >= 7 ? 'high' : 'medium',
      title: `${criticalPath.length} agents s’enchaînent l’un après l’autre`,
      detail: `La durée d’une exécution ne peut pas descendre sous celle de cette chaîne : ${criticalPath.map(name).join(' → ')}${criticalSeconds ? ` (environ ${nf(criticalSeconds / 60)} min d’après l’historique)` : ''}. Deux agents qui ne dépendent pas l’un de l’autre s’exécutent en même temps : reliez-les à la même source plutôt que l’un derrière l’autre.`,
      gain: 'la durée de chaque maillon retiré de la chaîne',
    })
  }

  // Lien direct doublé par un chemin plus long : il n'ajoute aucune contrainte d'ordre.
  const reaches = (from: string, to: string, skip: PipelineEdge): boolean => {
    const seen = new Set<string>()
    const stack = [from]
    while (stack.length > 0) {
      const id = stack.pop() as string
      if (seen.has(id)) continue
      seen.add(id)
      for (const e of out(id)) {
        if (e === skip) continue
        if (e.to_agent_id === to) return true
        stack.push(e.to_agent_id)
      }
    }
    return false
  }
  for (const e of forward) {
    if (!reaches(e.from_agent_id, e.to_agent_id, e)) continue
    advice.push({
      id: `redundant-${e.id}`,
      category: 'tokens',
      level: 'low',
      agentId: e.to_agent_id,
      title: `Lien ${name(e.from_agent_id)} → ${name(e.to_agent_id)} : déjà relié par un autre chemin`,
      detail: `${name(e.to_agent_id)} vient déjà après ${name(e.from_agent_id)} en passant par d’autres agents. Ce lien direct ne sert qu’à lui transmettre aussi le résultat brut de ${name(e.from_agent_id)}. S’il lui suffit du travail de l’agent intermédiaire, supprimez le lien : son entrée sera plus courte et le schéma plus lisible.`,
      gain: 'une entrée plus courte',
      action: { type: 'remove_edge', edgeId: e.id, label: 'Supprimer le lien' },
    })
  }

  // Deux relecteurs à la suite : le second n'a pas besoin du verdict du premier.
  for (const e of forward) {
    const a = byId.get(e.from_agent_id)
    const b = byId.get(e.to_agent_id)
    if (!a || !b || !looksReviewer(a) || !looksReviewer(b)) continue
    if (inc(b.id).length !== 1) continue
    const sources = inc(a.id).map((x) => x.from_agent_id)
    if (sources.length === 0) continue
    advice.push({
      id: `parallel-${e.id}`,
      category: 'speed',
      level: 'high',
      agentId: b.id,
      title: `${a.name} et ${b.name} peuvent relire en même temps`,
      detail: `Ce sont deux relecteurs placés l’un derrière l’autre : ${b.name} attend la fin de ${a.name} et reçoit son rapport au lieu du travail à relire. Branchés tous les deux sur ${sources.map(name).join(', ')}, ils travaillent en parallèle, chacun sur le travail d’origine.`,
      gain: seconds(a.id) > 0 ? `environ ${nf(seconds(a.id))} s par exécution` : `la durée de ${a.name}`,
      action: { type: 'parallelize', edge: e, sources, label: 'Mettre en parallèle' },
    })
  }

  if (agents.length > 1) {
    for (const a of agents) {
      if (flow.some((e) => e.from_agent_id === a.id || e.to_agent_id === a.id)) continue
      advice.push({
        id: `isolated-${a.id}`,
        category: 'speed',
        level: 'medium',
        agentId: a.id,
        title: `${a.name} n’est relié à aucun autre agent`,
        detail: 'Il s’exécute quand même, seul, sur la demande de départ, et personne n’utilise son résultat. Reliez-le à l’agent qui en a besoin, ou retirez-le du pipeline.',
        gain: 'un agent de moins à exécuter',
        action: { type: 'remove_agent', agentId: a.id, label: 'Retirer du pipeline' },
      })
    }
  }

  for (const a of agents) {
    const o = input.options[a.id]
    const s = stat.get(a.id)
    if (o && o.timeout_secs === 0 && (o.retries > 0 || (s && s.avg_seconds > 300))) {
      advice.push({
        id: `timeout-${a.id}`,
        category: 'speed',
        level: 'medium',
        agentId: a.id,
        title: `${a.name} : aucune durée maximale`,
        detail: `${s && s.avg_seconds > 300 ? `Un passage dure en moyenne ${nf(s.avg_seconds / 60)} min. ` : ''}Sans limite, un appel bloqué (modèle saturé, outil qui ne répond pas) immobilise tout le pipeline. Avec une durée maximale, la tentative est abandonnée puis relancée.`,
        action: { type: 'set_timeout', agentId: a.id, seconds: 900, label: 'Limiter à 15 min' },
      })
    }
    if (s && s.avg_seconds > 240 && s.runs > 0 && s.tool_calls / s.runs > 25) {
      advice.push({
        id: `slow-${a.id}`,
        category: 'speed',
        level: 'medium',
        agentId: a.id,
        title: `${a.name} : ${nf(s.tool_calls / s.runs)} appels d’outil par passage`,
        detail: 'Il explore beaucoup avant de produire. Dites-lui dans ses instructions où chercher (dossiers, fichiers clés) et quand s’arrêter, ou faites-lui passer par un agent précédent la liste des fichiers utiles.',
        gain: 'des minutes par exécution',
      })
    }
  }

  // ------------------------------------------------------------ MCP
  const configured = input.mcpServers.map((s) => s.name).filter(Boolean)
  const missing = new Map<string, { entry: (typeof MCP_CATALOG)[number]; agents: Agent[] }>()
  for (const a of agents) {
    const text = profile(a)
    const mine = (input.connections[a.id] ?? []).filter((c) => c.startsWith(MCP))
    const mode = mine.length === 0 ? 'all' : mine.includes(MCP_NONE) ? 'none' : 'some'
    const picked = mine.filter((c) => c !== MCP_NONE).map((c) => c.slice(MCP.length))
    const useful: string[] = []
    for (const entry of MCP_CATALOG) {
      if (!entry.keywords.test(text)) continue
      const existing = configured.find((n) => entry.aliases.test(n.toLowerCase()))
      if (existing) {
        useful.push(existing)
        if (mode === 'none' || (mode === 'some' && !picked.includes(existing))) {
          advice.push({
            id: `mcp-use-${a.id}-${existing}`,
            category: 'mcp',
            level: 'medium',
            agentId: a.id,
            title: `${a.name} : donnez-lui le serveur MCP « ${existing} »`,
            detail: `Son rôle s’y prête (${entry.purpose}), et ce serveur est déjà configuré, mais il ne lui est pas attribué.`,
            action: { type: 'set_mcp', agentId: a.id, servers: [...picked, existing], label: 'Attribuer' },
          })
        }
      } else {
        const wanted = missing.get(entry.server.name) ?? { entry, agents: [] }
        wanted.agents.push(a)
        missing.set(entry.server.name, wanted)
      }
    }
    // Tous les serveurs par défaut : chacun ajoute ses outils à chaque appel, même inutiles au rôle.
    if (mode === 'all' && configured.length > useful.length) {
      const extra = configured.filter((n) => !useful.includes(n))
      advice.push({
        id: `mcp-limit-${a.id}`,
        category: 'mcp',
        level: configured.length >= 3 ? 'medium' : 'low',
        agentId: a.id,
        title: `${a.name} : serveur${extra.length > 1 ? 's' : ''} MCP sans rapport avec son rôle (${extra.join(', ')})`,
        detail: `Par défaut un agent reçoit les outils de tous les serveurs MCP. Rien dans son rôle n’indique qu’il se sert de : ${extra.join(', ')}. Leurs définitions d’outils sont pourtant envoyées à chaque appel.${useful.length > 0 ? ` À garder : ${useful.join(', ')}.` : ''}`,
        gain: 'moins de jetons par appel et moins d’outils parmi lesquels choisir',
        action: { type: 'set_mcp', agentId: a.id, servers: useful, label: useful.length === 0 ? 'Ne lui en donner aucun' : `Garder ${useful.join(', ')}` },
      })
    }
  }

  // Un serveur absent est proposé une seule fois, pour tous les agents à qui il servirait.
  for (const { entry, agents: targets } of missing.values()) {
    advice.push({
      id: `mcp-add-${entry.server.name}`,
      category: 'mcp',
      level: entry.server.name === 'git' && targets.some(looksReviewer) ? 'high' : 'low',
      title: `Serveur MCP « ${entry.server.name} » conseillé pour ${targets.length} agent${targets.length > 1 ? 's' : ''}`,
      detail: `Utilité : ${entry.purpose}. Agents concernés : ${targets.map((t) => t.name).join(', ')}. Il n’est pas encore configuré. Commande : ${entry.server.command} ${entry.server.args.join(' ')} (nécessite ${entry.needs} sur ce poste ; le paquet est téléchargé au premier lancement).`,
      action: { type: 'add_mcp', agentIds: targets.map((t) => t.id), others: agents.filter((a) => !targets.includes(a)).map((a) => a.id), server: entry.server, label: 'Ajouter et attribuer' },
    })
  }

  // Le même conseil répété agent par agent noie les autres : à partir de trois, il est fusionné.
  const merged: Advice[] = []
  for (const group of ['tools', 'iterations'] as const) {
    const items = advice.filter((x) => x.group === group)
    if (items.length < 3) continue
    const names = items.map((x) => name(x.agentId ?? '')).join(', ')
    const toolActions = items.map((x) => x.action).filter((x): x is AdviceAction => x?.type === 'set_tools')
    for (const x of items) advice.splice(advice.indexOf(x), 1)
    merged.push(
      group === 'tools'
        ? {
            id: 'tools-all',
            category: 'tokens',
            level: 'high',
            title: `${items.length} agents reçoivent tous les outils, sans filtre`,
            detail: `La définition de chaque outil est envoyée à chaque appel du modèle, qu’il serve ou non au rôle. Agents concernés : ${names}. Dans l’onglet Outils de chaque agent, gardez ceux de son rôle (un relecteur n’a pas besoin d’écrire des fichiers) : il choisira aussi plus vite et se trompera moins.`,
            gain: `environ ${nf(items.reduce((n, x) => n + Math.max(0, (input.toolCount[x.agentId ?? ''] ?? 0) - 8) * TOOL_TOKENS, 0))} jetons par tour complet en gardant 8 outils par agent`,
            action: toolActions.length > 0 ? { type: 'batch', actions: toolActions, summary: `Limite ${toolActions.length} agent${toolActions.length > 1 ? 's' : ''} aux outils qu’ils ont réellement appelés, aux outils de lecture de base et à ceux de leurs serveurs MCP. Les agents sans historique ne sont pas touchés.`, label: `Filtrer les outils de ${toolActions.length} agent${toolActions.length > 1 ? 's' : ''}` } : undefined,
          }
        : {
            id: 'iterations-all',
            category: 'tokens',
            level: 'medium',
            title: `${items.length} agents sans vraie limite d’étapes`,
            detail: `Un agent qui tourne en rond consomme jusqu’à sa limite, et chaque étape renvoie tout l’historique de l’échange. Agents concernés : ${names}. ${STEP_LIMIT} étapes suffisent à la plupart des rôles et bornent le coût d’un dérapage ; la limite reste réglable dans la fiche de chaque agent.`,
            action: { type: 'set_iterations', agentIds: items.map((x) => x.agentId ?? ''), value: STEP_LIMIT, label: `Limiter à ${STEP_LIMIT} étapes` },
          },
    )
  }
  advice.push(...merged)

  // Seuls les conseils à vrai impact sur le coût ou la durée sont gardés : pas de « à envisager », pas de
  // serveur MCP « utile » sans effet mesurable (seul l'allègement des outils ou un relecteur sans git compte).
  const worthIt = (x: Advice) => {
    if (x.level === 'low') return false
    if (x.category === 'mcp') return x.level === 'high' || x.id.startsWith('mcp-limit')
    return true
  }
  const kept = advice.filter(worthIt)
  const rank: Record<AdviceLevel, number> = { high: 0, medium: 1, low: 2 }
  kept.sort((x, y) => rank[x.level] - rank[y.level])
  return { advice: kept, fixedTokens, criticalPath: criticalPath.map(name), criticalSeconds }
}

/** Entrées `mcp:` correspondant à une sélection de serveurs (liste vide = aucun serveur). */
export const mcpEntries = (servers: string[]): string[] => (servers.length === 0 ? [MCP_NONE] : [...new Set(servers)].map((s) => MCP + s))
