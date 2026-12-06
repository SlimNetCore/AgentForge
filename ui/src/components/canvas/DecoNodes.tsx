import { NodeResizer, type Node, type NodeProps } from '@xyflow/react'
import { ChevronDown, ChevronRight, GripVertical, Palette, X } from 'lucide-react'
import { useEffect, useState } from 'react'

import { DECO_COLORS, GROUP_HEADER, nextColor, type CanvasGroup, type CanvasNote } from '@/lib/canvasDeco'
import { cn } from '@/lib/utils'

type Box = { x: number; y: number; w: number; h: number }

export type NoteNodeData = { note: CanvasNote; onChange: (patch: Partial<CanvasNote>) => void; onDelete: () => void }
export type NoteFlowNode = Node<NoteNodeData, 'note'>
export type GroupNodeData = { group: CanvasGroup; count: number; onChange: (patch: Partial<CanvasGroup>) => void; onDelete: () => void }
export type GroupFlowNode = Node<GroupNodeData, 'group'>

/** Poignée de déplacement : seul cet élément permet de faire glisser une note ou un groupe. */
export const DECO_HANDLE = 'deco-handle'

const tool = 'rounded p-0.5 text-muted-foreground hover:bg-accent hover:text-foreground'
const box = (p: { x: number; y: number; width: number; height: number }): Box => ({ x: Math.round(p.x), y: Math.round(p.y), w: Math.round(p.width), h: Math.round(p.height) })

/** Note adhésive : un commentaire libre posé sur le canevas. */
export function NoteNode({ data, selected }: NodeProps<NoteFlowNode>) {
  const { note, onChange, onDelete } = data
  const [text, setText] = useState(note.text)
  useEffect(() => setText(note.text), [note.text])
  return (
    <div className={cn('flex h-full w-full flex-col rounded-md border shadow-sm backdrop-blur-sm', DECO_COLORS[note.color].note)} data-testid="canvas-note">
      <NodeResizer isVisible={selected} minWidth={140} minHeight={80} onResizeEnd={(_, p) => onChange(box(p))} />
      <div className={cn(DECO_HANDLE, 'flex cursor-grab items-center gap-1 px-1 pt-1')}>
        <GripVertical className="size-3.5 text-muted-foreground" />
        <span className="flex-1 text-[10px] tracking-wide text-muted-foreground uppercase">Note</span>
        <button type="button" className={cn(tool, 'nodrag')} title={`Couleur : ${DECO_COLORS[note.color].label}`} onClick={() => onChange({ color: nextColor(note.color) })}>
          <Palette className="size-3.5" />
        </button>
        <button type="button" className={cn(tool, 'nodrag')} title="Supprimer la note" onClick={onDelete}>
          <X className="size-3.5" />
        </button>
      </div>
      <textarea
        className="nodrag nowheel min-h-0 flex-1 resize-none bg-transparent px-2 pb-2 text-xs leading-snug outline-none placeholder:text-muted-foreground/60"
        placeholder="Écrire une note…"
        aria-label="Texte de la note"
        value={text}
        onChange={(e) => setText(e.target.value)}
        onBlur={() => text !== note.text && onChange({ text })}
      />
    </div>
  )
}

/** Groupe (couloir) : un cadre titré qui rassemble des agents ; le déplacer les emmène, le replier les masque. */
export function GroupNode({ data, selected }: NodeProps<GroupFlowNode>) {
  const { group, count, onChange, onDelete } = data
  const [title, setTitle] = useState(group.title)
  useEffect(() => setTitle(group.title), [group.title])
  const Chevron = group.collapsed ? ChevronRight : ChevronDown
  return (
    <div className={cn('h-full w-full rounded-xl border border-dashed', DECO_COLORS[group.color].group)} data-testid="canvas-group">
      {!group.collapsed && <NodeResizer isVisible={selected} minWidth={240} minHeight={140} handleClassName="pointer-events-auto" lineClassName="pointer-events-auto" onResizeEnd={(_, p) => onChange(box(p))} />}
      <div className={cn(DECO_HANDLE, 'pointer-events-auto flex cursor-grab items-center gap-1 rounded-t-xl px-2')} style={{ height: GROUP_HEADER }}>
        <button
          type="button"
          className={cn(tool, 'nodrag')}
          title={group.collapsed ? 'Déplier le groupe' : 'Replier le groupe (masque ce qu’il contient)'}
          aria-expanded={!group.collapsed}
          onClick={() => onChange({ collapsed: !group.collapsed })}
        >
          <Chevron className="size-4" />
        </button>
        <span className={cn('size-2 shrink-0 rounded-full', DECO_COLORS[group.color].swatch)} />
        <input
          className="nodrag min-w-0 flex-1 bg-transparent text-xs font-medium outline-none placeholder:text-muted-foreground/60"
          placeholder="Nom du groupe"
          aria-label="Nom du groupe"
          value={title}
          onChange={(e) => setTitle(e.target.value)}
          onBlur={() => title !== group.title && onChange({ title })}
          onKeyDown={(e) => e.key === 'Enter' && e.currentTarget.blur()}
        />
        <span className="shrink-0 text-[10px] text-muted-foreground" title="Éléments dans ce groupe">
          {count}
        </span>
        <button type="button" className={cn(tool, 'nodrag')} title={`Couleur : ${DECO_COLORS[group.color].label}`} onClick={() => onChange({ color: nextColor(group.color) })}>
          <Palette className="size-3.5" />
        </button>
        <button type="button" className={cn(tool, 'nodrag')} title="Supprimer le groupe (son contenu reste)" onClick={onDelete}>
          <X className="size-3.5" />
        </button>
      </div>
    </div>
  )
}
