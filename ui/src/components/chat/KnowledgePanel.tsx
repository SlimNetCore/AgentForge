import { Database, FolderGit2, Plus, RefreshCw, Trash2 } from 'lucide-react'
import { useState } from 'react'

import { SimpleSelect } from '@/components/SimpleSelect'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { api, errorMessage } from '@/lib/api'
import type { KbSource, KnowledgeBase, KnowledgeScope } from '@/lib/types'
import { useAppStore } from '@/stores/app'

const SOURCE_KINDS = [
  { value: 'folder' as const, label: 'Dossier (code, docs, PDF)' },
  { value: 'git' as const, label: 'Dépôt Git' },
  { value: 'confluence' as const, label: 'Espace Confluence' },
]
const SCOPES = [
  { value: 'agent' as const, label: 'Agent (privée)' },
  { value: 'team' as const, label: 'Équipe (pipeline)' },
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
  agentId: string
  kbs: KnowledgeBase[]
  onChanged: () => void
}

export function KnowledgePanel({ agentId, kbs, onChanged }: Props) {
  const pipelines = useAppStore((s) => s.pipelines)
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
  const [scope, setScope] = useState<KnowledgeScope>('agent')
  const [teamId, setTeamId] = useState<string | null>(null)
  const [embedding, setEmbedding] = useState('ollama:nomic-embed-text')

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
  const valid = name.trim() && (kind === 'confluence' ? baseUrl && email && space : path) && (scope === 'agent' || teamId)

  const create = () =>
    guard('create', async () => {
      const kb = await api.kbCreate({
        name: name.trim(),
        scope,
        ownerId: scope === 'agent' ? agentId : teamId,
        source: source(),
        embeddingSpec: embedding,
      })
      setOpen(false)
      setName('')
      setPath('')
      const r = await api.kbIndex(kb.id)
      return `« ${kb.name} » indexée : ${r.files_indexed} fichiers, ${r.chunks_added} segments.`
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
        {kbs.length === 0 && <p className="text-sm text-muted-foreground">Aucune source accessible à cet agent.</p>}
        <ul className="flex flex-col gap-2">
          {kbs.map((kb) => (
            <li key={kb.id} className="rounded-lg border p-2.5 text-sm">
              <div className="flex items-center justify-between gap-2">
                <span className="flex min-w-0 items-center gap-1.5 font-medium">
                  <FolderGit2 className="size-3.5 shrink-0" />
                  <span className="truncate">{kb.name}</span>
                </span>
                <Badge variant="outline">{kb.scope === 'team' ? 'équipe' : 'agent'}</Badge>
              </div>
              <div className="mt-1 truncate text-xs text-muted-foreground" title={describeSource(kb.source)}>
                {describeSource(kb.source)}
              </div>
              <div className="text-[11px] text-muted-foreground/70">
                {kb.embedding_model} · dim {kb.dimension}
              </div>
              <div className="mt-2 flex gap-2">
                <Button
                  size="xs"
                  variant="outline"
                  disabled={busy === kb.id}
                  onClick={() =>
                    void guard(kb.id, async () => {
                      const r = await api.kbIndex(kb.id)
                      return `Réindexation : ${r.files_indexed} nouveaux/modifiés, ${r.files_unchanged} inchangés, ${r.files_removed} retirés.${r.files_skipped.length ? ` Ignorés : ${r.files_skipped.join(' ; ')}.` : ''}`
                    })
                  }
                >
                  <RefreshCw className={busy === kb.id ? 'animate-spin' : ''} /> Indexer
                </Button>
                <Button size="xs" variant="ghost" onClick={() => void guard(kb.id, () => api.kbDelete(kb.id))}>
                  <Trash2 /> Supprimer
                </Button>
              </div>
            </li>
          ))}
        </ul>
        {notice && <p className="mt-3 text-xs text-emerald-400">{notice}</p>}
        {error && <p className="mt-3 text-xs text-destructive">{error}</p>}
      </div>

      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Ajouter une source</DialogTitle>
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
            <div className="grid grid-cols-2 gap-3">
              <div className="grid gap-1.5">
                <Label>Portée</Label>
                <SimpleSelect value={scope} onChange={setScope} options={SCOPES} />
              </div>
              {scope === 'team' && (
                <div className="grid gap-1.5">
                  <Label>Pipeline</Label>
                  <SimpleSelect value={teamId} onChange={setTeamId} placeholder="Choisir…" options={pipelines.map((p) => ({ value: p.id, label: p.name }))} />
                </div>
              )}
            </div>
            <div className="grid gap-1.5">
              <Label>Modèle d’embedding</Label>
              <SimpleSelect value={embedding} onChange={setEmbedding} options={EMBEDDINGS} />
            </div>
          </div>
          <DialogFooter>
            <Button disabled={!valid || busy === 'create'} onClick={() => void create()}>
              {busy === 'create' ? 'Indexation…' : 'Créer et indexer'}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  )
}
