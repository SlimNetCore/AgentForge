import { Database, FolderGit2, Pencil, Plus, RefreshCw, Square, Trash2 } from 'lucide-react'
import { useState } from 'react'

import { MultiSelect } from '@/components/MultiSelect'
import { SimpleSelect } from '@/components/SimpleSelect'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { api, errorMessage } from '@/lib/api'
import type { IndexProgress, IndexReport, KbSource, KnowledgeBase, KnowledgeScope } from '@/lib/types'
import { useAppStore } from '@/stores/app'

const SOURCE_KINDS = [
  { value: 'folder' as const, label: 'Dossier (code, docs, PDF)' },
  { value: 'git' as const, label: 'Dépôt Git' },
  { value: 'confluence' as const, label: 'Espace Confluence' },
]
type Sharing = 'agents' | 'team'
const SHARINGS = [
  { value: 'agents' as const, label: 'Agents choisis' },
  { value: 'team' as const, label: 'Toute une équipe (pipeline)' },
]
const EMBEDDINGS = [
  { value: 'ollama:nomic-embed-text', label: 'Ollama · nomic-embed-text (local)' },
  { value: 'openai:text-embedding-3-small', label: 'OpenAI · text-embedding-3-small' },
  { value: 'hash:256', label: 'Hash 256 (hors-ligne, sans sémantique)' },
]

export const describeSource = (s: unknown): string => {
  const src = s as KbSource
  if (src?.type === 'confluence') return `Confluence · ${src.space_key}`
  if (src?.type === 'git') return `Git · ${src.path}`
  if (src?.type === 'folder') return src.path
  return '—'
}

interface Props {
  /** Agent avec lequel on discute. */
  agentId: string
  /** Toutes les bases. */
  kbs: KnowledgeBase[]
  /** Bases que l'agent courant peut interroger. */
  accessible: string[]
  /** Agents auxquels chaque base est attribuée. */
  links: Record<string, string[]>
  /** Par base : [fichiers, extraits] indexés. */
  stats: Record<string, [number, number]>
  onChanged: () => void
}

const nf = (n: number) => n.toLocaleString('fr-FR')

/** Bilan d'une indexation, en une phrase. */
const summary = (r: IndexReport) =>
  `${r.cancelled ? 'Indexation arrêtée' : 'Indexation terminée'} en ${r.seconds.toLocaleString('fr-FR', { maximumFractionDigits: r.seconds < 10 ? 1 : 0 })} s : ${nf(r.files_indexed)} nouveaux/modifiés (${nf(r.chunks_added)} extraits), ${nf(r.files_unchanged)} inchangés, ${nf(r.files_removed)} retirés.` +
  (r.cancelled ? ' Relancez pour reprendre là où elle s’est arrêtée.' : '') +
  (r.files_ocr.length ? ` Lus par reconnaissance de texte (OCR) : ${r.files_ocr.join(', ')}.` : '') +
  (r.files_skipped.length ? ` Ignorés : ${r.files_skipped.join(' ; ')}.` : '')

export function KnowledgePanel({ agentId, kbs, accessible, links, stats, onChanged }: Props) {
  const [progress, setProgress] = useState<Record<string, IndexProgress>>({})
  const index = async (kb: KnowledgeBase) => {
    try {
      return summary(await api.kbIndex(kb.id, (p) => setProgress((cur) => ({ ...cur, [kb.id]: p }))))
    } finally {
      setProgress((cur) => {
        const next = { ...cur }
        delete next[kb.id]
        return next
      })
    }
  }
  const pipelines = useAppStore((s) => s.pipelines)
  const agents = useAppStore((s) => s.agents)
  const [newAgents, setNewAgents] = useState<string[]>([agentId])
  const [open, setOpen] = useState(false)
  const [busy, setBusy] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)

  const [name, setName] = useState('')
  const [kind, setKind] = useState<KbSource['type']>('folder')
  const [path, setPath] = useState('')
  const [baseUrl, setBaseUrl] = useState('')
  const [email, setEmail] = useState('')
  const [space, setSpace] = useState('')
  const [scope, setScope] = useState<Sharing>('agents')
  const [teamId, setTeamId] = useState<string | null>(null)
  const [embedding, setEmbedding] = useState('ollama:nomic-embed-text')
  // Modification d'une base existante : même formulaire, pré-rempli.
  const [editing, setEditing] = useState<KnowledgeBase | null>(null)
  const openEdit = (kb: KnowledgeBase) => {
    const src = kb.source as KbSource
    setEditing(kb)
    setName(kb.name)
    setKind(src?.type ?? 'folder')
    setPath(src && 'path' in src ? src.path : '')
    setBaseUrl(src?.type === 'confluence' ? src.base_url : '')
    setEmail(src?.type === 'confluence' ? src.email : '')
    setSpace(src?.type === 'confluence' ? src.space_key : '')
    setEmbedding(kb.embedding_model)
    setOpen(true)
  }
  const closeForm = (o: boolean) => {
    setOpen(o)
    if (!o) setEditing(null)
  }

  const guard = async (key: string, fn: () => Promise<string | void>) => {
    setBusy(key)
    setError(null)
    setNotice(null)
    try {
      const msg = await fn()
      if (msg) setNotice(msg)
      onChanged()
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setBusy(null)
    }
  }

  const source = (): KbSource =>
    kind === 'confluence' ? { type: 'confluence', base_url: baseUrl, email, space_key: space } : { type: kind, path }
  const valid = name.trim() && (kind === 'confluence' ? baseUrl && email && space : path) && (editing || (scope === 'agents' ? newAgents.length > 0 : teamId))

  const save = () =>
    guard('create', async () => {
      if (!editing) return
      const reembed = embedding !== editing.embedding_model
      const kb = await api.kbUpdate({ kbId: editing.id, name: name.trim(), source: source(), embeddingSpec: embedding })
      setOpen(false)
      setEditing(null)
      return `« ${kb.name} » modifiée${reembed ? ' (nouveau modèle : l’index a été vidé)' : ''} — ${await index(kb)}`
    })

  /** Agents qui utilisent la base : son propriétaire (base privée d'origine) et ceux qui ont été ajoutés. */
  const usedBy = (kb: KnowledgeBase) => [...new Set([...(kb.scope === 'agent' && kb.owner_id ? [kb.owner_id] : []), ...(links[kb.id] ?? [])])]
  const toggleAgent = (kb: KnowledgeBase, id: string) => {
    const cur = links[kb.id] ?? []
    void guard(`agents:${kb.id}`, () => api.kbAgentsSet(kb.id, cur.includes(id) ? cur.filter((x) => x !== id) : [...cur, id]))
  }

  const create = () =>
    guard('create', async () => {
      const kb = await api.kbCreate({
        name: name.trim(),
        // « Agents choisis » : base sans propriétaire, attribuée agent par agent.
        scope: 'team' satisfies KnowledgeScope,
        ownerId: scope === 'team' ? teamId : null,
        source: source(),
        embeddingSpec: embedding,
      })
      if (scope === 'agents') await api.kbAgentsSet(kb.id, newAgents)
      setOpen(false)
      setName('')
      setPath('')
      return `« ${kb.name} » — ${await index(kb)}`
    })

  return (
    <div className="flex min-h-0 flex-col">
      <div className="flex items-center justify-between p-3">
        <span className="flex items-center gap-2 text-sm font-medium">
          <Database className="size-4" /> Sources de connaissance
        </span>
        <Button size="sm" onClick={() => setOpen(true)}>
          <Plus className="size-3.5" /> Ajouter
        </Button>
      </div>
      <div className="flex-1 overflow-y-auto px-3 pb-3">
        {kbs.length === 0 && <p className="text-sm text-muted-foreground">Aucune base de connaissance. Ajoutez-en une, puis choisissez les agents qui l’utilisent.</p>}
        <ul className="flex flex-col gap-2">
          {kbs.map((kb) => (
            <li key={kb.id} className="rounded-lg border p-2.5 text-sm">
              <div className="flex items-center justify-between gap-2">
                <span className="flex min-w-0 items-center gap-1.5 font-medium">
                  <FolderGit2 className="size-3.5 shrink-0" />
                  <span className="truncate">{kb.name}</span>
                </span>
                {accessible.includes(kb.id) ? (
                  <Badge title="Cette base est interrogée par le chat de l’agent sélectionné et sera incluse dans son export en application">dans le chat · exportée</Badge>
                ) : (
                  <Badge variant="outline" title="Cette base n’est pas attribuée à l’agent sélectionné : le chat ne l’interroge pas et l’export ne l’inclut pas">hors chat · non exportée</Badge>
                )}
              </div>
              <div className="mt-1 truncate text-xs text-muted-foreground" title={describeSource(kb.source)}>
                {describeSource(kb.source)}
              </div>
              <div className="text-[11px] text-muted-foreground/70">
                {kb.embedding_model} · dim {kb.dimension}
                {stats[kb.id] ? ` · ${nf(stats[kb.id][0])} fichiers · ${nf(stats[kb.id][1])} extraits` : ''}
              </div>
              {progress[kb.id] && <IndexBar p={progress[kb.id]} onStop={() => void api.kbIndexCancel(kb.id)} />}
              <div className="mt-2 grid gap-1" data-testid="kb-agents">
                <span className="text-[11px] text-muted-foreground">
                  Agents qui utilisent cette base{kb.scope === 'team' && kb.owner_id ? ` (en plus de l’équipe « ${pipelines.find((p) => p.id === kb.owner_id)?.name ?? 'pipeline supprimé'} »)` : ''}
                </span>
                <MultiSelect
                  options={agents.map((a) => ({ value: a.id, label: a.name, description: a.role, locked: kb.scope === 'agent' && kb.owner_id === a.id ? 'propriétaire de la base' : undefined }))}
                  selected={usedBy(kb)}
                  onToggle={(id) => toggleAgent(kb, id)}
                  placeholder="Choisir les agents…"
                  noun="agent(s)"
                />
              </div>
              <div className="mt-2 flex gap-2">
                <Button
                  size="xs"
                  variant="outline"
                  disabled={busy === kb.id}
                  onClick={() => void guard(kb.id, () => index(kb))}
                >
                  <RefreshCw className={busy === kb.id ? 'animate-spin' : ''} /> Indexer
                </Button>
                <Button size="xs" variant="outline" onClick={() => openEdit(kb)}>
                  <Pencil /> Modifier
                </Button>
                <Button size="xs" variant="ghost" onClick={() => void guard(kb.id, () => api.kbDelete(kb.id))}>
                  <Trash2 /> Supprimer
                </Button>
              </div>
            </li>
          ))}
        </ul>
        {notice && <p className="mt-3 text-xs text-state-success">{notice}</p>}
        {error && <p className="mt-3 text-xs text-destructive">{error}</p>}
      </div>

      <Dialog open={open} onOpenChange={closeForm}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{editing ? `Modifier « ${editing.name} »` : 'Ajouter une source'}</DialogTitle>
          </DialogHeader>
          <div className="grid gap-3">
            <div className="grid gap-1.5">
              <Label htmlFor="kb-name">Nom</Label>
              <Input id="kb-name" value={name} onChange={(e) => setName(e.target.value)} />
            </div>
            <div className="grid gap-1.5">
              <Label>Type de source</Label>
              <SimpleSelect value={kind} onChange={setKind} options={SOURCE_KINDS} />
            </div>
            {kind === 'confluence' ? (
              <>
                <div className="grid gap-1.5">
                  <Label htmlFor="kb-url">URL Confluence</Label>
                  <Input id="kb-url" value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} placeholder="https://monentreprise.atlassian.net/wiki" />
                </div>
                <div className="grid grid-cols-2 gap-3">
                  <div className="grid gap-1.5">
                    <Label htmlFor="kb-email">E-mail</Label>
                    <Input id="kb-email" value={email} onChange={(e) => setEmail(e.target.value)} />
                  </div>
                  <div className="grid gap-1.5">
                    <Label htmlFor="kb-space">Clé d’espace</Label>
                    <Input id="kb-space" value={space} onChange={(e) => setSpace(e.target.value)} />
                  </div>
                </div>
                <p className="text-xs text-muted-foreground">Le jeton API se configure dans Paramètres → Confluence.</p>
              </>
            ) : (
              <div className="grid gap-1.5">
                <Label htmlFor="kb-path">Chemin local</Label>
                <Input id="kb-path" value={path} onChange={(e) => setPath(e.target.value)} placeholder="C:\projets\mon-repo" />
              </div>
            )}
            {!editing && (
            <div className="grid grid-cols-2 gap-3">
              <div className="grid gap-1.5">
                <Label>Utilisée par</Label>
                <SimpleSelect value={scope} onChange={setScope} options={SHARINGS} />
              </div>
              {scope === 'agents' && (
                <div className="grid gap-1.5">
                  <Label>Agents</Label>
                  <MultiSelect
                    options={agents.map((a) => ({ value: a.id, label: a.name, description: a.role }))}
                    selected={newAgents}
                    onToggle={(id) => setNewAgents((cur) => (cur.includes(id) ? cur.filter((x) => x !== id) : [...cur, id]))}
                    placeholder="Choisir les agents…"
                    noun="agent(s)"
                  />
                </div>
              )}
              {scope === 'team' && (
                <div className="grid gap-1.5">
                  <Label>Pipeline</Label>
                  <SimpleSelect value={teamId} onChange={setTeamId} placeholder="Choisir…" options={pipelines.map((p) => ({ value: p.id, label: p.name }))} />
                </div>
              )}
            </div>
            )}
            <div className="grid gap-1.5">
              <Label>Modèle d’embedding</Label>
              <SimpleSelect value={embedding} onChange={setEmbedding} options={EMBEDDINGS} />
              {editing && embedding !== editing.embedding_model && <p className="text-xs text-state-waiting">Changer de modèle vide l’index : tout sera ré-indexé (peut être long).</p>}
            </div>
          </div>
          <DialogFooter>
            <Button disabled={!valid || busy === 'create'} onClick={() => void (editing ? save() : create())}>
              {busy === 'create' ? 'Indexation…' : editing ? 'Enregistrer et ré-indexer' : 'Créer et indexer'}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  )
}

/** Avancement d'une indexation : barre, fichiers traités, débit, et arrêt. */
function IndexBar({ p, onStop }: { p: IndexProgress; onStop: () => void }) {
  const pct = p.files_total > 0 ? Math.min(100, Math.round((p.files_done / p.files_total) * 100)) : 0
  const left = p.files_per_second > 0 ? Math.round((p.files_total - p.files_done) / p.files_per_second) : 0
  return (
    <div className="mt-2 grid gap-1" data-testid="index-progress">
      <div className="h-1.5 overflow-hidden rounded-full bg-muted" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct} aria-label="Avancement de l’indexation">
        <div className="h-full rounded-full bg-primary transition-[width] duration-300" style={{ width: `${pct}%` }} />
      </div>
      <div className="flex items-center justify-between gap-2 text-[11px] text-muted-foreground">
        <span>
          {p.phase === 'scan'
            ? 'Parcours du dossier…'
            : `${nf(p.files_done)} / ${nf(p.files_total)} fichiers · ${nf(Math.round(p.files_per_second))} fichiers/s${left > 5 ? ` · reste ~${left < 90 ? `${left} s` : `${Math.round(left / 60)} min`}` : ''}`}
        </span>
        <button type="button" onClick={onStop} className="flex items-center gap-1 rounded px-1 hover:bg-accent hover:text-foreground" title="Arrêter : ce qui est indexé reste acquis">
          <Square className="size-3" /> Arrêter
        </button>
      </div>
    </div>
  )
}
