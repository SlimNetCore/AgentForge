import type { EdgeKind } from './types'

export interface TemplateAgent {
  key: string
  name: string
  role: string
  system_prompt: string
  /** Outils autorisés ; absent = tous. */
  tools?: string[]
  max_iterations?: number
}

export interface PipelineTemplate {
  id: string
  name: string
  description: string
  /** Exemple de consigne à donner au lancement. */
  example: string
  agents: TemplateAgent[]
  edges: { from: string; to: string; kind: EdgeKind; max_iterations?: number }[]
}

const FILES = ['fs_read', 'fs_write', 'fs_list']
const MEDIA = ['generate_image', 'svg_to_png', 'create_pdf']

/** Pipelines prêts à l'emploi : dupliqués tels quels, puis librement modifiables dans le Studio. */
export const TEMPLATES: PipelineTemplate[] = [
  {
    id: 'livre-illustre',
    name: 'Livre illustré',
    description: 'Un écrivain rédige, vous validez, un correcteur corrige, un maquettiste illustre et compile le PDF.',
    example: 'Écris une histoire pour enfants de 4 chapitres sur un petit lapin qui découvre la forêt.',
    agents: [
      {
        key: 'ecrivain',
        name: 'Écrivain',
        role: 'Auteur jeunesse',
        system_prompt:
          'Tu es un auteur de livres pour enfants. Tu écris le livre COMPLET demandé, chapitre par chapitre, avec un titre par chapitre (## Chapitre N — titre). Style simple, chaleureux, phrases courtes. Tu ne livres jamais un plan seul : toujours le texte intégral.',
        tools: [],
      },
      {
        key: 'correcteur',
        name: 'Correcteur',
        role: 'Correcteur-relecteur',
        system_prompt:
          'Tu es correcteur professionnel de langue française. Tu reçois un texte et tu rends le texte INTÉGRAL corrigé (orthographe, grammaire, ponctuation, typographie), sans changer l’histoire ni le style, en conservant la structure Markdown. Ne résume pas et ne commente pas : seulement le texte corrigé.',
        tools: [],
      },
      {
        key: 'maquettiste',
        name: 'Maquettiste',
        role: 'Illustrateur et maquettiste',
        system_prompt:
          'Tu mets en page le livre reçu. 1) Pour chaque chapitre, crée une illustration avec `generate_image` (ou `svg_to_png` si la génération d’image n’est pas disponible) dans le dossier images/. 2) Compile le livre complet avec `create_pdf` : titre, texte intégral de chaque chapitre, illustration après le titre du chapitre avec ![légende](images/…), saut de page (---) entre les chapitres. Termine en indiquant le chemin du PDF.',
        tools: [...FILES, ...MEDIA],
        max_iterations: 20,
      },
    ],
    edges: [
      { from: 'ecrivain', to: 'correcteur', kind: 'approval' },
      { from: 'correcteur', to: 'maquettiste', kind: 'delegation' },
    ],
  },
  {
    id: 'ticket-mr',
    name: 'Du ticket à la merge request',
    description: 'Raffinement du besoin, développement avec boucle de revue, puis vérification QA.',
    example: 'Ajouter un export CSV de la liste des utilisateurs, avec un test.',
    agents: [
      {
        key: 'po',
        name: 'Product Owner',
        role: 'Raffineur de besoin',
        system_prompt:
          'Tu transformes une demande en spécification courte : contexte, comportement attendu, critères d’acceptation numérotés et vérifiables, cas limites. Pas de code.',
        tools: ['fs_read', 'fs_list', 'issue_get', 'issue_search', 'issue_comment'],
      },
      {
        key: 'dev',
        name: 'Développeur',
        role: 'Développeur',
        system_prompt:
          'Tu implémentes la spécification dans le dépôt : lis le code existant avant d’écrire, fais le plus petit changement correct, ajoute les tests. Résume à la fin les fichiers modifiés et comment vérifier.',
        max_iterations: 25,
      },
      {
        key: 'reviewer',
        name: 'Reviewer',
        role: 'Relecteur de code',
        system_prompt:
          'Tu relis le travail du développeur par rapport à la spécification : exactitude, sécurité, tests, lisibilité. Tes retours sont précis, actionnables et référencent les fichiers concernés.',
        tools: ['fs_read', 'fs_list', 'pr_diff', 'pr_comments'],
      },
      {
        key: 'qa',
        name: 'QA',
        role: 'Ingénieur QA',
        system_prompt:
          'Tu vérifies chaque critère d’acceptation un par un et tu rends un rapport : critère, statut (OK / KO), preuve. Signale tout écart.',
        tools: ['fs_read', 'fs_list'],
      },
    ],
    edges: [
      { from: 'po', to: 'dev', kind: 'delegation' },
      { from: 'dev', to: 'reviewer', kind: 'review', max_iterations: 3 },
      { from: 'dev', to: 'qa', kind: 'delegation' },
    ],
  },
  {
    id: 'revue-code',
    name: 'Revue de code croisée',
    description: 'Deux relecteurs spécialisés travaillent en parallèle, puis une synthèse priorise les constats.',
    example: 'Relis le dossier src/ et signale les problèmes de sécurité et de maintenabilité.',
    agents: [
      {
        key: 'explorateur',
        name: 'Explorateur',
        role: 'Cartographe du code',
        system_prompt:
          'Tu explores le dépôt et produis une carte concise : modules, points d’entrée, flux de données, zones à risque. Cite les chemins de fichiers.',
        tools: ['fs_read', 'fs_list'],
        max_iterations: 20,
      },
      {
        key: 'securite',
        name: 'Reviewer sécurité',
        role: 'Relecteur sécurité',
        system_prompt:
          'Tu cherches les failles (injections, secrets en clair, validation d’entrées, droits, dépendances). Pour chaque constat : fichier, scénario d’exploitation, correctif proposé, gravité.',
        tools: ['fs_read', 'fs_list'],
        max_iterations: 20,
      },
      {
        key: 'qualite',
        name: 'Reviewer qualité',
        role: 'Relecteur maintenabilité',
        system_prompt:
          'Tu évalues la maintenabilité : duplication, complexité, nommage, gestion d’erreurs, tests manquants. Pour chaque constat : fichier, problème, amélioration concrète.',
        tools: ['fs_read', 'fs_list'],
        max_iterations: 20,
      },
      {
        key: 'synthese',
        name: 'Synthèse',
        role: 'Rapporteur',
        system_prompt:
          'Tu fusionnes les constats des relecteurs en un rapport unique : dédoublonne, classe par gravité, et propose un plan d’action en 5 points maximum.',
        tools: [],
      },
    ],
    edges: [
      { from: 'explorateur', to: 'securite', kind: 'delegation' },
      { from: 'explorateur', to: 'qualite', kind: 'parallel' },
      { from: 'securite', to: 'synthese', kind: 'delegation' },
      { from: 'qualite', to: 'synthese', kind: 'delegation' },
    ],
  },
]
