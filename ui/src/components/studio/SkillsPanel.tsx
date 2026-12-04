import { Check, Plus, Trash2, X } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'

import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { RichText } from '@/components/RichText'
import { VersionHistory } from '@/components/VersionHistory'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { Textarea } from '@/components/ui/textarea'
import { api, errorMessage } from '@/lib/api'
import type { Skill } from '@/lib/types'
import { SKILL_TEMPLATE, timeAgo } from '@/lib/ui'
import { useAppStore } from '@/stores/app'
import { useLiveStore } from '@/stores/live'

/** Extrait `name` et `description` du frontmatter YAML d'un SKILL.md. */
function parseManifest(content: string): { name: string; description: string } | null {
  const m = /^---\r?\n([\s\S]*?)\r?\n---/.exec(content)
  if (!m) return null
  const field = (k: string) => new RegExp(`^${k}:\\s*(.+)$`, 'm').exec(m[1])?.[1]?.trim().replace(/^["']|["']$/g, '')
  const name = field('name')
  const description = field('description')
  return name && description ? { name, description } : null
}

export function SkillsPanel() {
  const agents = useAppStore((s) => s.agents)
  const finished = useLiveStore((s) => s.finishedCount)
  const [skills, setSkills] = useState<Skill[]>([])
  const [selected, setSelected] = useState<string | 'new' | null>(null)
  const [content, setContent] = useState(SKILL_TEMPLATE)
  const [error, setError] = useState<string | null>(null)

  const reload = useCallback(async () => setSkills(await api.skillList()), [])
  useEffect(() => {
    void reload()
  }, [reload, finished])

  const guard = async (fn: () => Promise<unknown>) => {
    setError(null)
    try {
      await fn()
      await reload()
    } catch (e) {
      setError(errorMessage(e))
    }
  }

  const open = (s: Skill | 'new') => {
    setError(null)
    if (s === 'new') {
      setSelected('new')
      setContent(SKILL_TEMPLATE)
    } else {
      setSelected(s.id)
      setContent(s.content)
    }
  }

  const create = () =>
    guard(async () => {
      const meta = parseManifest(content)
      if (!meta) throw 'Le frontmatter doit contenir « name » et « description ».'
      const skill = await api.skillCreate({
        id: crypto.randomUUID(),
        name: meta.name,
        description: meta.description,
        content,
        origin: 'static',
        status: 'approved',
        agent_id: null,
        created_at: new Date().toISOString(),
      })
      setSelected(skill.id)
    })

  const current = skills.find((s) => s.id === selected)
  const dirty = !!current && content !== current.content
  const save = () =>
    guard(async () => {
      if (!current) return
      if (!parseManifest(content)) throw 'Le frontmatter doit contenir « name » et « description ».'
      await api.skillUpdate(current.id, content)
    })
  const pending = skills.filter((s) => s.status === 'pending')
  const ownerName = (id: string | null) => agents.find((a) => a.id === id)?.name

  return (
    <div className="grid h-full min-h-0 grid-cols-[320px_1fr]">
      <div className="flex min-h-0 flex-col border-r">
        <div className="flex items-center justify-between p-3">
          <span className="text-sm font-medium">Skills ({skills.length})</span>
          <Button size="sm" onClick={() => open('new')}>
            <Plus className="size-3.5" /> Nouveau
          </Button>
        </div>
        <div className="flex-1 overflow-y-auto px-3 pb-3">
          {pending.length > 0 && (
            <div className="mb-3 rounded-lg border border-amber-500/40 bg-amber-500/5 p-2">
              <div className="mb-1 text-xs font-medium text-amber-300">À valider ({pending.length})</div>
              {pending.map((s) => (
                <div key={s.id} className="flex items-center justify-between gap-2 py-1 text-sm">
                  <button type="button" className="min-w-0 truncate text-left hover:underline" onClick={() => open(s)}>
                    {s.name}
                  </button>
                  <span className="flex shrink-0 gap-1">
                    <Button size="icon-xs" variant="outline" title="Approuver" onClick={() => void guard(() => api.skillSetStatus(s.id, 'approved'))}>
                      <Check />
                    </Button>
                    <Button size="icon-xs" variant="outline" title="Rejeter" onClick={() => void guard(() => api.skillSetStatus(s.id, 'rejected'))}>
                      <X />
                    </Button>
                  </span>
                </div>
              ))}
            </div>
          )}
          <ul className="flex flex-col gap-1.5">
            {skills
              .filter((s) => s.status !== 'pending')
              .map((s) => (
                <li key={s.id}>
                  <button
                    type="button"
                    onClick={() => open(s)}
                    className={`w-full rounded-lg border p-2 text-left text-sm hover:bg-accent ${selected === s.id ? 'bg-accent' : ''}`}
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="truncate font-medium">{s.name}</span>
                      <Badge variant="outline">{s.origin === 'learned' ? 'appris' : 'statique'}</Badge>
                    </div>
                    <div className="truncate text-xs text-muted-foreground">{s.description}</div>
                  </button>
                </li>
              ))}
          </ul>
        </div>
      </div>

      <div className="flex min-h-0 flex-col gap-3 overflow-y-auto p-4">
        {selected === null && <p className="text-sm text-muted-foreground">Sélectionnez un skill ou créez-en un (manifeste SKILL.md).</p>}
        {selected !== null && (
          <>
            {current && (
              <div className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
                <Badge variant="outline">{current.status}</Badge>
                {current.agent_id && <span>Propriétaire : {ownerName(current.agent_id) ?? '?'}</span>}
                <span>{timeAgo(current.created_at)}</span>
                {dirty && <span className="text-amber-300">modifications non enregistrées</span>}
              </div>
            )}
            <Tabs defaultValue={current ? 'preview' : 'edit'} key={selected} className="min-h-0 flex-1 gap-2">
              <TabsList>
                <TabsTrigger value="preview">Aperçu</TabsTrigger>
                <TabsTrigger value="edit">Éditeur</TabsTrigger>
              </TabsList>
              <TabsContent value="preview">
                <RichText text={content} />
              </TabsContent>
              <TabsContent value="edit">
                <Textarea className="min-h-[50vh] font-mono text-xs" value={content} onChange={(e) => setContent(e.target.value)} />
              </TabsContent>
            </Tabs>
            {error && <p className="text-sm text-destructive">{error}</p>}
            <div className="flex gap-2">
              {selected === 'new' && <Button onClick={() => void create()}>Créer le skill</Button>}
              {current && (
                <Button disabled={!dirty} onClick={() => void save()}>
                  Enregistrer les modifications
                </Button>
              )}
              {current && <VersionHistory entityType="skill" entityId={current.id} currentText={current.content} toText={(c) => c} onRestored={() => void reload()} />}
              {current && dirty && (
                <Button variant="outline" onClick={() => setContent(current.content)}>
                  Annuler
                </Button>
              )}
              {current && (
                <Button
                  variant="destructive"
                  onClick={() =>
                    void guard(async () => {
                      await api.skillDelete(current.id)
                      setSelected(null)
                    })
                  }
                >
                  <Trash2 className="size-4" /> Supprimer
                </Button>
              )}
            </div>
          </>
        )}
      </div>
    </div>
  )
}
